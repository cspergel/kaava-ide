//! What the hooks told the supervisor, per tab, in memory only (M8 S2a and S2b, kaava-native
//! `docs/M8-signal.md`: "What the supervisor keeps", "When an ask closes", "Turn and the tab's
//! state", the caps).
//!
//! [`HookBook::apply`] is pure: no socket, no clock of its own. It takes one event already judged
//! as the tab's own (D8) and returns what changed ([`Effect`]); the hub sends the states, points
//! the Spy and looks for the process.
//!
//! - **Order is not promised:** each event is its own process, so a `SubagentStop` can arrive
//!   before its `SubagentStart`. Every rule stands in arrival order; the same event twice changes
//!   nothing.
//! - **Asks** are raised by the hooks and lowered by hooks and the old sources, never by a timer.
//! - **Results** (an agent's last message) and an open ask's whole command are the only text kept;
//!   both are sent only to the client that asks.
use std::collections::{HashMap, VecDeque};

use kaava_ipc::{
    SessionId,
    hooks::{AgentReport, Ask, AskKind, HookState, ReportGone, Turn},
    label,
};

use crate::hook_scan::Taken;

/// Open asks shown per tab.
pub const ASKS_MAX: usize = 8;
/// Agents remembered per tab.
pub const AGENTS_MAX: usize = 256;
/// Results held per tab, and their bytes.
pub const RESULTS_TAB: usize = 64;
pub const RESULT_BYTES_TAB: usize = 512 * 1024;
/// Results' bytes held in all tabs.
pub const RESULT_BYTES_ALL: usize = 4 * 1024 * 1024;
/// Files named per agent.
pub const FILES_MAX: usize = 32;
const FILE_CHARS: usize = 160;
const LABEL_MAX: usize = 80;
/// The lead's key among a tab's actors.
const LEAD: &str = "";

/// What [`HookBook::apply`] changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// The tab's state changed: its watchers are to be told (paced).
    Publish(SessionId),
    /// The tab's own Claude named its conversation (a new one, or a first).
    Conversation { tab: SessionId, id: String, cwd: Option<String> },
    /// The tab's agents changed (a row to add, a result held): the Spy's state is to be sent again.
    SpyChanged(SessionId),
}

#[derive(Debug, Clone)]
struct AskHeld {
    ask: Ask,
    /// The whole input (a command, a file's whole path, an address): [`crate::hook_scan::COMMAND_MAX`] at most.
    detail: Option<Box<str>>,
    detail_cut: bool,
    actor: String,
}

#[derive(Debug, Clone, Default)]
pub struct AgentHeld {
    pub agent_type: Option<String>,
    pub started_at: u64,
    pub stopped_at: Option<u64>,
    /// When it stopped, in the book's order (the oldest finished is dropped first).
    stop_seq: Option<u64>,
    result: Option<Box<str>>,
    result_bytes: u32,
    result_cut: bool,
    gone: Option<ReportGone>,
    files: Vec<Box<str>>,
    files_more: u32,
}

impl AgentHeld {
    pub fn has_result(&self) -> bool {
        self.result.is_some()
    }

    pub fn files_n(&self) -> u32 {
        u32::try_from(self.files.len()).unwrap_or(u32::MAX).saturating_add(self.files_more)
    }
}

#[derive(Debug, Default)]
struct TabHooks {
    /// The tab's folder, for showing paths relative to it.
    folder: Option<String>,
    conversation: Option<String>,
    turn: Turn,
    /// What the turn was before the first ask opened (it goes back when the last closes).
    turn_before: Option<Turn>,
    turn_at: u64,
    turn_n: u32,
    seq: u64,
    asks: VecDeque<AskHeld>,
    /// By (conversation, agent id).
    agents: HashMap<(String, String), AgentHeld>,
    /// Order the agents were made in, for forgetting the oldest finished.
    order: VecDeque<(String, String)>,
    dropped: u32,
}

/// Every tab's hook state.
#[derive(Debug, Default)]
pub struct HookBook {
    tabs: HashMap<SessionId, TabHooks>,
    next_seq: u64,
    next_ask: u64,
    result_bytes: usize,
}

/// A newer state for every change: `seq` only rises within a run.
fn bump(next: &mut u64) -> u64 {
    *next += 1;
    *next
}

impl HookBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Tab `id`'s folder (its shell's or Claude's start folder), for relative paths.
    pub fn folder(&mut self, id: SessionId, folder: Option<String>) {
        self.tabs.entry(id).or_default().folder = folder;
    }

    /// Applies one event of tab `tab`, taken at `now` (Unix ms). The event is the tab's own (D8).
    pub fn apply(&mut self, tab: SessionId, taken: &Taken, now: u64) -> Vec<Effect> {
        let seq = bump(&mut self.next_seq);
        let t = self.tabs.entry(tab).or_default();
        t.seq = seq;
        let sig = &taken.signal;
        let actor = sig.agent_id.clone().unwrap_or_default();
        let conv = sig.claude_session.clone().or_else(|| t.conversation.clone()).unwrap_or_default();
        let mut out = vec![Effect::Publish(tab)];
        let mut spy = false;
        let event = sig.event.as_str();

        // A conversation the tab did not have: named (SessionStart, or the first event heard).
        if let Some(c) = &sig.claude_session
            && t.conversation.as_deref() != Some(c)
            && (sig.agent_id.is_none() || t.conversation.is_none())
        {
            let had = t.conversation.is_some();
            t.conversation = Some(c.clone());
            if had {
                // Another conversation (`/clear`, `/resume`): its asks are the old one's.
                t.asks.clear();
                t.turn_before = None;
                set_turn(t, Turn::Idle, now);
            }
            out.push(Effect::Conversation { tab, id: c.clone(), cwd: taken.cwd.clone() });
        }

        // Any later event of an actor but a Notification closes that actor's asks.
        if event != "Notification" && event != "PermissionRequest" {
            close_actor(t, &actor, now);
        }

        match event {
            "SessionStart" => {
                t.asks.clear();
                t.turn_before = None;
                set_turn(t, Turn::Idle, now);
            }
            "SessionEnd" => {
                t.asks.clear();
                t.turn_before = None;
                set_turn(t, Turn::Ended, now);
            }
            "UserPromptSubmit" if sig.agent_id.is_none() => {
                t.turn_n = t.turn_n.saturating_add(1);
                set_turn(t, Turn::Working, now);
            }
            "Stop" if sig.agent_id.is_none() => set_turn(t, Turn::Done, now),
            "PermissionRequest" => {
                let tool = sig.tool_name.clone().unwrap_or_default();
                let (label, more, detail) = ask_label(&tool, taken);
                let id = bump(&mut self.next_ask);
                let detail_cut = taken.cut && taken.command.is_some();
                open_ask(t, AskHeld { ask: Ask { id, kind: AskKind::Permission, agent_id: sig.agent_id.clone(), agent_type: sig.agent_type.clone(), tool, label, more, at: now, detail: detail.is_some() }, detail, detail_cut, actor: actor.clone() }, now);
            }
            "Notification" => match sig.notification_type.as_deref() {
                Some("permission_prompt") if !t.asks.iter().any(|a| a.actor == actor) => {
                    let id = bump(&mut self.next_ask);
                    open_ask(t, AskHeld { ask: Ask { id, kind: AskKind::Permission, agent_id: sig.agent_id.clone(), agent_type: sig.agent_type.clone(), at: now, ..Default::default() }, detail: None, detail_cut: false, actor: actor.clone() }, now);
                }
                Some("agent_needs_input") if sig.agent_id.is_some() => {
                    let id = bump(&mut self.next_ask);
                    open_ask(t, AskHeld { ask: Ask { id, kind: AskKind::Question, agent_id: sig.agent_id.clone(), agent_type: sig.agent_type.clone(), at: now, ..Default::default() }, detail: None, detail_cut: false, actor: actor.clone() }, now);
                }
                // idle_prompt comes a minute after every finished turn (Done says it already);
                // agent_completed and any other type: no change.
                _ => {}
            },
            "SubagentStart" => {
                if let Some(a) = &sig.agent_id {
                    let key = (conv.clone(), a.clone());
                    if !t.agents.contains_key(&key) {
                        t.agents.insert(key.clone(), AgentHeld { agent_type: sig.agent_type.clone(), started_at: now, ..Default::default() });
                        t.order.push_back(key);
                        forget_agents(t);
                        spy = true;
                    }
                }
            }
            "SubagentStop" => {
                if let Some(a) = &sig.agent_id {
                    let key = (conv.clone(), a.clone());
                    if !t.agents.contains_key(&key) {
                        t.order.push_back(key.clone());
                    }
                    let held = t.agents.entry(key).or_insert_with(|| AgentHeld { agent_type: sig.agent_type.clone(), started_at: now, ..Default::default() });
                    held.stopped_at.get_or_insert(now);
                    held.stop_seq = Some(seq);
                    if let Some(r) = &taken.result {
                        let old = held.result.as_ref().map_or(0, |r| r.len());
                        held.result = Some(r.clone());
                        held.result_bytes = taken.result_bytes;
                        held.result_cut = taken.result_bytes as usize > r.len();
                        held.gone = None;
                        self.result_bytes = self.result_bytes - old + r.len();
                    }
                    forget_agents(t);
                    spy = true;
                }
            }
            "PostToolUse" => {
                if let Some(f) = &taken.file {
                    let shown = show_path(f, t.folder.as_deref());
                    let key = (conv.clone(), if actor.is_empty() { LEAD.to_owned() } else { actor.clone() });
                    if !t.agents.contains_key(&key) && !actor.is_empty() {
                        t.order.push_back(key.clone());
                    }
                    let held = t.agents.entry(key).or_insert_with(|| AgentHeld { agent_type: sig.agent_type.clone(), started_at: now, ..Default::default() });
                    if !held.files.iter().any(|x| **x == *shown) {
                        if held.files.len() < FILES_MAX {
                            held.files.push(shown.into_boxed_str());
                        } else {
                            held.files_more = held.files_more.saturating_add(1);
                        }
                        spy = true;
                    }
                }
            }
            _ => {}
        }
        if spy {
            out.push(Effect::SpyChanged(tab));
        }
        self.cap_results();
        out
    }

    /// The pid file's `waitingFor` was set after the asks opened and is now empty: every ask of
    /// tab `id` closes. Whether anything changed.
    pub fn waiting_cleared(&mut self, id: SessionId, now: u64) -> bool {
        let Some(t) = self.tabs.get_mut(&id) else { return false };
        if t.asks.is_empty() {
            return false;
        }
        t.asks.clear();
        let back = t.turn_before.take().unwrap_or(Turn::Working);
        set_turn(t, back, now);
        t.seq = bump(&mut self.next_seq);
        true
    }

    /// The tab's Claude process ended: its asks close and its turn is Ended (its results stay).
    pub fn claude_ended(&mut self, id: SessionId, now: u64) -> bool {
        let Some(t) = self.tabs.get_mut(&id) else { return false };
        t.asks.clear();
        t.turn_before = None;
        set_turn(t, Turn::Ended, now);
        t.seq = bump(&mut self.next_seq);
        true
    }

    /// Tab `id` is gone: everything it held is dropped.
    pub fn ended(&mut self, id: SessionId) {
        if let Some(t) = self.tabs.remove(&id) {
            self.result_bytes -= t.agents.values().filter_map(|a| a.result.as_ref()).map(|r| r.len()).sum::<usize>();
        }
    }

    /// Everything is dropped (the setting turned off).
    pub fn clear(&mut self) {
        self.tabs.clear();
        self.result_bytes = 0;
    }

    /// One event of tab `id` was dropped by the rate cap.
    pub fn dropped(&mut self, id: SessionId) {
        self.tabs.entry(id).or_default().dropped += 1;
    }

    /// Tab `id`'s state, for a client.
    pub fn state(&self, id: SessionId) -> Option<HookState> {
        let t = self.tabs.get(&id)?;
        let asks: Vec<Ask> = t.asks.iter().take(ASKS_MAX).map(|a| a.ask.clone()).collect();
        Some(HookState {
            seq: t.seq,
            conversation: t.conversation.clone(),
            turn: t.turn,
            turn_at: t.turn_at,
            asks_more: u32::try_from(t.asks.len().saturating_sub(ASKS_MAX)).unwrap_or(u32::MAX),
            asks,
            dropped: t.dropped,
        })
    }

    /// The tabs with a state.
    pub fn tabs(&self) -> Vec<SessionId> {
        let mut v: Vec<_> = self.tabs.iter().filter(|(_, t)| t.seq > 0).map(|(id, _)| *id).collect();
        v.sort_unstable();
        v
    }

    /// Open ask `ask`'s whole input in tab `id`: `None` once it closed.
    pub fn ask_detail(&self, id: SessionId, ask: u64) -> Option<(String, bool)> {
        let a = self.tabs.get(&id)?.asks.iter().find(|a| a.ask.id == ask)?;
        a.detail.as_ref().map(|d| (d.to_string(), a.detail_cut))
    }

    /// Agent `agent` of tab `id` (its current conversation first, then any), for the Spy's rows.
    pub fn agent(&self, id: SessionId, agent: &str) -> Option<&AgentHeld> {
        let t = self.tabs.get(&id)?;
        let conv = t.conversation.clone().unwrap_or_default();
        t.agents.get(&(conv, agent.to_owned())).or_else(|| t.agents.iter().find(|((_, a), _)| a == agent).map(|(_, h)| h))
    }

    /// The tab's agents of its current conversation (id, held), oldest first.
    pub fn agents_now(&self, id: SessionId) -> Vec<(String, &AgentHeld)> {
        let Some(t) = self.tabs.get(&id) else { return Vec::new() };
        let conv = t.conversation.clone().unwrap_or_default();
        t.order.iter().filter(|(c, a)| *c == conv && !a.is_empty()).filter_map(|k| t.agents.get(k).map(|h| (k.1.clone(), h))).collect()
    }

    /// The answer to `agent_report` for agent `agent` (none: the lead) of tab `id`.
    pub fn report(&self, id: SessionId, agent: Option<&str>) -> AgentReport {
        let mut r = AgentReport { session_id: id, agent: agent.map(str::to_owned), ..Default::default() };
        let Some(t) = self.tabs.get(&id) else {
            r.gone = Some(ReportGone::Ended);
            return r;
        };
        let held = agent.map_or_else(|| self.agent(id, LEAD), |a| self.agent(id, a));
        let Some(h) = held else {
            r.gone = Some(ReportGone::NotKept);
            return r;
        };
        let _ = t;
        r.result = h.result.as_ref().map(|s| s.to_string());
        r.result_bytes = h.result_bytes;
        r.result_cut = h.result_cut;
        r.files = h.files.iter().map(|f| f.to_string()).collect();
        r.files_more = h.files_more;
        if r.result.is_none() {
            r.gone = Some(h.gone.unwrap_or(ReportGone::NotKept));
        }
        r
    }

    /// Bytes of results held in all tabs.
    pub fn result_bytes(&self) -> usize {
        self.result_bytes
    }

    /// The caps: 64 results and 512 KB a tab, 4 MB in all; the oldest finished goes first.
    fn cap_results(&mut self) {
        for t in self.tabs.values_mut() {
            loop {
                let held: Vec<_> = t.agents.iter().filter(|(_, a)| a.result.is_some()).map(|(k, a)| (k.clone(), a.result.as_ref().map_or(0, |r| r.len()), a.stop_seq.unwrap_or(0))).collect();
                let bytes: usize = held.iter().map(|(_, b, _)| b).sum();
                if held.len() <= RESULTS_TAB && bytes <= RESULT_BYTES_TAB {
                    break;
                }
                let Some((k, b, _)) = held.into_iter().min_by_key(|(_, _, s)| *s) else { break };
                if let Some(a) = t.agents.get_mut(&k) {
                    a.result = None;
                    a.gone = Some(ReportGone::Dropped);
                }
                self.result_bytes -= b;
            }
        }
        while self.result_bytes > RESULT_BYTES_ALL {
            let oldest = self.tabs.iter().flat_map(|(id, t)| t.agents.iter().filter(|(_, a)| a.result.is_some()).map(move |(k, a)| (*id, k.clone(), a.stop_seq.unwrap_or(0)))).min_by_key(|(_, _, s)| *s);
            let Some((id, k, _)) = oldest else { break };
            if let Some(a) = self.tabs.get_mut(&id).and_then(|t| t.agents.get_mut(&k)) {
                self.result_bytes -= a.result.take().map_or(0, |r| r.len());
                a.gone = Some(ReportGone::Dropped);
            }
        }
    }
}

fn set_turn(t: &mut TabHooks, turn: Turn, now: u64) {
    if t.asks.is_empty() {
        if t.turn != turn {
            t.turn = turn;
            t.turn_at = now;
        }
    } else {
        // While asks are open the tab says Needs you; this is what it goes back to.
        t.turn_before = Some(turn);
    }
}

fn open_ask(t: &mut TabHooks, ask: AskHeld, now: u64) {
    // The same actor asking again replaces its older ask.
    t.asks.retain(|a| a.actor != ask.actor);
    if t.turn_before.is_none() {
        t.turn_before = Some(if t.turn == Turn::NeedsYou { Turn::Working } else { t.turn });
    }
    t.asks.push_back(ask);
    if t.turn != Turn::NeedsYou {
        t.turn = Turn::NeedsYou;
        t.turn_at = now;
    }
}

fn close_actor(t: &mut TabHooks, actor: &str, now: u64) {
    let before = t.asks.len();
    t.asks.retain(|a| a.actor != actor);
    if before > 0 && t.asks.is_empty() {
        let back = t.turn_before.take().unwrap_or(Turn::Working);
        t.turn = back;
        t.turn_at = now;
    }
}

/// Forgets the oldest finished agents past [`AGENTS_MAX`] (the Spy's `folded` still counts them).
fn forget_agents(t: &mut TabHooks) {
    while t.order.len() > AGENTS_MAX {
        let Some(i) = t.order.iter().position(|k| t.agents.get(k).is_some_and(|a| a.stopped_at.is_some())) else { break };
        if let Some(k) = t.order.remove(i) {
            t.agents.remove(&k);
        }
    }
}

/// An ask's label, the commands it does not name, and the whole input kept for "Show the whole
/// command" (question 2).
fn ask_label(tool: &str, taken: &Taken) -> (Option<String>, u32, Option<Box<str>>) {
    let cut = |s: String| if s.chars().count() > LABEL_MAX { format!("{}…", s.chars().take(LABEL_MAX).collect::<String>()) } else { s };
    if let Some(cmd) = &taken.command {
        let (l, more) = label::command(cmd);
        return (l.map(cut), more, Some(cmd.clone()));
    }
    if let Some(f) = &taken.file {
        return (Some(cut(label::file(f))), 0, Some(f.clone().into_boxed_str()));
    }
    if let Some(u) = &taken.url {
        return (label::host(u).map(cut), 0, Some(u.clone().into_boxed_str()));
    }
    let _ = tool;
    (None, 0, None)
}

/// A path as the Spy shows a target: relative to the tab's folder with forward slashes when under
/// it (compared without case, either separator, a `\\?\` prefix dropped); else the last folder and
/// the name. Never a whole path: it holds the user's name.
pub fn show_path(path: &str, folder: Option<&str>) -> String {
    let norm = |s: &str| s.trim_start_matches(r"\\?\").replace('\\', "/");
    let p = norm(path);
    if let Some(f) = folder {
        let f = norm(f);
        let f = f.trim_end_matches('/');
        if !f.is_empty() && p.len() > f.len() + 1 && p[..f.len()].eq_ignore_ascii_case(f) && p.as_bytes()[f.len()] == b'/' {
            return cap_chars(&p[f.len() + 1..]);
        }
    }
    let parts: Vec<&str> = p.trim_end_matches('/').rsplit('/').take(2).collect();
    let shown = match parts.as_slice() {
        [name, dir] if !dir.is_empty() && !dir.ends_with(':') => format!("{dir}/{name}"),
        [name, ..] => (*name).to_owned(),
        [] => String::new(),
    };
    cap_chars(&shown)
}

fn cap_chars(s: &str) -> String {
    let n = s.chars().count();
    if n > FILE_CHARS { format!("…{}", s.chars().skip(n - FILE_CHARS + 1).collect::<String>()) } else { s.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(event: &str) -> Taken {
        let mut t = Taken::default();
        t.signal.event = event.into();
        t.signal.claude_session = Some("c1".into());
        t
    }
    fn agent(mut t: Taken, id: &str) -> Taken {
        t.signal.agent_id = Some(id.into());
        t.signal.agent_type = Some("Explore".into());
        t
    }
    fn bash(cmd: &str) -> Taken {
        let mut t = ev("PermissionRequest");
        t.signal.tool_name = Some("Bash".into());
        t.command = Some(cmd.into());
        t
    }
    fn note(kind: &str) -> Taken {
        let mut t = ev("Notification");
        t.signal.notification_type = Some(kind.into());
        t
    }

    #[test]
    fn an_ask_opens_needs_you_and_the_same_actors_next_event_closes_it() {
        let mut b = HookBook::new();
        b.apply(1, &ev("UserPromptSubmit"), 10);
        b.apply(1, &bash("cd app && npm test -- --token=x | tee log"), 20);
        let s = b.state(1).unwrap();
        assert_eq!(s.turn, Turn::NeedsYou);
        assert_eq!(s.asks.len(), 1);
        assert_eq!((s.asks[0].label.as_deref(), s.asks[0].more, s.asks[0].detail), (Some("npm test"), 1, true));
        assert!(!format!("{s:?}").contains("token=x"), "no argument in a state");
        // Another actor's event leaves it.
        b.apply(1, &agent(ev("SubagentStart"), "a1"), 25);
        assert_eq!(b.state(1).unwrap().asks.len(), 1);
        // The lead's next event closes it, and the turn goes back.
        b.apply(1, &ev("Stop"), 30);
        let s = b.state(1).unwrap();
        assert!(s.asks.is_empty());
        assert_eq!(s.turn, Turn::Done);
    }

    #[test]
    fn a_notification_six_seconds_later_does_not_close_its_own_ask() {
        let mut b = HookBook::new();
        b.apply(1, &bash("npm test"), 10);
        b.apply(1, &note("permission_prompt"), 6010);
        let s = b.state(1).unwrap();
        assert_eq!(s.asks.len(), 1, "no second, nameless ask either");
        assert_eq!(s.asks[0].tool, "Bash");
    }

    #[test]
    fn a_nameless_permission_prompt_still_raises_one() {
        let mut b = HookBook::new();
        b.apply(1, &note("permission_prompt"), 10);
        let s = b.state(1).unwrap();
        assert_eq!((s.turn, s.asks.len(), s.asks[0].tool.as_str()), (Turn::NeedsYou, 1, ""));
    }

    #[test]
    fn two_agents_ask_and_each_closes_its_own() {
        let mut b = HookBook::new();
        b.apply(1, &agent(bash("cargo test"), "a1"), 10);
        b.apply(1, &agent(bash("npm run build"), "a2"), 11);
        assert_eq!(b.state(1).unwrap().asks.len(), 2);
        b.apply(1, &agent(ev("SubagentStop"), "a1"), 12);
        let s = b.state(1).unwrap();
        assert_eq!(s.asks.len(), 1);
        assert_eq!(s.asks[0].agent_id.as_deref(), Some("a2"));
        assert_eq!(s.turn, Turn::NeedsYou);
    }

    #[test]
    fn a_ninth_ask_counts_in_asks_more() {
        let mut b = HookBook::new();
        for i in 0..9 {
            b.apply(1, &agent(bash("cargo test"), &format!("a{i}")), 10);
        }
        let s = b.state(1).unwrap();
        assert_eq!((s.asks.len(), s.asks_more), (8, 1));
    }

    #[test]
    fn waiting_for_set_then_empty_closes_every_ask() {
        let mut b = HookBook::new();
        b.apply(1, &ev("UserPromptSubmit"), 1);
        b.apply(1, &bash("npm test"), 2);
        b.apply(1, &agent(bash("cargo test"), "a1"), 3);
        assert!(b.waiting_cleared(1, 4));
        let s = b.state(1).unwrap();
        assert!(s.asks.is_empty());
        assert_eq!(s.turn, Turn::Working);
        assert!(!b.waiting_cleared(1, 5), "nothing open, nothing changed");
    }

    #[test]
    fn stop_before_start_makes_a_finished_agent() {
        let mut b = HookBook::new();
        let mut stop = agent(ev("SubagentStop"), "a1");
        stop.result = Some("done".into());
        stop.result_bytes = 4;
        b.apply(1, &stop, 10);
        b.apply(1, &agent(ev("SubagentStart"), "a1"), 11);
        let a = b.agent(1, "a1").unwrap();
        assert_eq!(a.stopped_at, Some(10));
        assert!(a.has_result());
    }

    #[test]
    fn the_same_event_twice_changes_nothing() {
        let mut b = HookBook::new();
        let fx = b.apply(1, &agent(ev("SubagentStart"), "a1"), 10);
        assert!(fx.contains(&Effect::SpyChanged(1)));
        let fx = b.apply(1, &agent(ev("SubagentStart"), "a1"), 11);
        assert!(!fx.contains(&Effect::SpyChanged(1)));
        assert_eq!(b.agents_now(1).len(), 1);
    }

    #[test]
    fn clear_starts_a_conversation_and_keeps_the_old_ones_results() {
        let mut b = HookBook::new();
        let mut stop = agent(ev("SubagentStop"), "a1");
        stop.result = Some("old result".into());
        stop.result_bytes = 10;
        b.apply(1, &stop, 10);
        b.apply(1, &bash("npm test"), 11);
        let mut start = ev("SessionStart");
        start.signal.claude_session = Some("c2".into());
        start.source = Some("clear".into());
        let fx = b.apply(1, &start, 12);
        assert!(fx.iter().any(|e| matches!(e, Effect::Conversation { id, .. } if id == "c2")));
        let s = b.state(1).unwrap();
        assert!(s.asks.is_empty(), "the old conversation's asks closed");
        assert_eq!(s.conversation.as_deref(), Some("c2"));
        assert!(b.agents_now(1).is_empty(), "the new conversation has no agents yet");
        assert_eq!(b.report(1, Some("a1")).result.as_deref(), Some("old result"), "the old one's result stays");
    }

    #[test]
    fn idle_prompt_changes_nothing() {
        let mut b = HookBook::new();
        b.apply(1, &ev("Stop"), 10);
        b.apply(1, &note("idle_prompt"), 70_000);
        let s = b.state(1).unwrap();
        assert_eq!((s.turn, s.asks.len(), s.turn_at), (Turn::Done, 0, 10));
    }

    #[test]
    fn a_question_names_its_agent() {
        let mut b = HookBook::new();
        b.apply(1, &agent(note("agent_needs_input"), "a1"), 10);
        let s = b.state(1).unwrap();
        assert_eq!((s.asks[0].kind, s.asks[0].agent_id.as_deref()), (AskKind::Question, Some("a1")));
    }

    #[test]
    fn an_ask_detail_for_a_closed_ask_has_no_text() {
        let mut b = HookBook::new();
        b.apply(1, &bash("cd app && npm test -- --watch=false"), 10);
        let id = b.state(1).unwrap().asks[0].id;
        assert_eq!(b.ask_detail(1, id).map(|(t, _)| t).as_deref(), Some("cd app && npm test -- --watch=false"));
        b.apply(1, &ev("Stop"), 11);
        assert_eq!(b.ask_detail(1, id), None);
        assert_eq!(b.ask_detail(2, id), None, "another tab's id finds nothing");
    }

    #[test]
    fn a_result_is_cut_and_the_caps_drop_the_oldest_finished() {
        let mut b = HookBook::new();
        for i in 0..65u64 {
            let mut stop = agent(ev("SubagentStop"), &format!("a{i}"));
            stop.result = Some("r".repeat(100).into());
            stop.result_bytes = 100;
            b.apply(1, &stop, i);
        }
        assert_eq!(b.report(1, Some("a0")).gone, Some(ReportGone::Dropped), "the 65th dropped the oldest finished");
        assert!(b.report(1, Some("a64")).result.is_some());
        assert_eq!(b.result_bytes(), 64 * 100);
        // Four megabytes in all, across tabs.
        let big = "x".repeat(15 * 1024);
        for tab in 2..12u32 {
            for i in 0..30 {
                let mut stop = agent(ev("SubagentStop"), &format!("t{tab}-{i}"));
                stop.result = Some(big.clone().into());
                stop.result_bytes = 15 * 1024;
                b.apply(tab, &stop, 1000 + u64::from(tab) * 100 + i);
            }
        }
        assert!(b.result_bytes() <= RESULT_BYTES_ALL);
        b.ended(1);
        assert!(b.report(1, Some("a64")).gone == Some(ReportGone::Ended));
    }

    #[test]
    fn a_tabs_end_frees_its_results() {
        let mut b = HookBook::new();
        let mut stop = agent(ev("SubagentStop"), "a1");
        stop.result = Some("abc".into());
        stop.result_bytes = 3;
        b.apply(1, &stop, 1);
        assert_eq!(b.result_bytes(), 3);
        b.ended(1);
        assert_eq!(b.result_bytes(), 0);
    }

    #[test]
    fn an_agent_report_for_another_tabs_agent_is_gone_not_found_elsewhere() {
        let mut b = HookBook::new();
        let mut stop = agent(ev("SubagentStop"), "a1");
        stop.result = Some("mine".into());
        stop.result_bytes = 4;
        b.apply(1, &stop, 1);
        b.apply(2, &ev("Stop"), 2);
        let r = b.report(2, Some("a1"));
        assert_eq!((r.result, r.gone), (None, Some(ReportGone::NotKept)));
    }

    #[test]
    fn files_are_counted_once_and_shown_relative() {
        let mut b = HookBook::new();
        b.folder(1, Some(r"C:\Work\App".into()));
        for p in [r"c:\work\app\src\A.rs", r"\\?\C:\Work\App\src\A.rs", "C:/Work/App/src/b.rs", r"D:\other\deep\x.rs"] {
            let mut e = agent(ev("PostToolUse"), "a1");
            e.signal.tool_name = Some("Edit".into());
            e.file = Some(p.into());
            b.apply(1, &e, 1);
        }
        let r = b.report(1, Some("a1"));
        assert_eq!(r.files, ["src/A.rs", "src/b.rs", "deep/x.rs"]);
    }

    #[test]
    fn a_path_outside_shows_no_home_folder() {
        assert_eq!(show_path(r"C:\Users\someone\notes\todo.md", Some(r"C:\Work")), "notes/todo.md");
        assert_eq!(show_path(r"C:\a.txt", None), "a.txt");
    }
}
