//! The call an agent that is not Claude runs now (2026-12-20, the adapters plan, Task C3 cut to the agents
//! card's line): for each linked tab of one, its transcript read as it grows, read-only, by the neutral
//! tailer and its adapter's own records ([`super::Adapter::records`]), and told as a [`SpyState`] (its
//! lead's `tool`, `tools`, `model` and `effort`; no children of theirs are read).
//!
//! - **What is read:** only the linked conversation's transcript ([`super::Adapter::transcript`]), from where the last
//!   read stopped. Never its first read's whole history again: the first read of a tab's transcript
//!   counts its calls and keeps only one still open.
//! - **When:** one thread for every such tab. It sleeps while none works; while one works or waits
//!   for its user (its phase: [`CallSpy::phase`]), it looks at that transcript's size
//!   every [`EVERY`] and reads only when it grew. A turn's end reads once more, then nothing runs.
//! - **Told:** through `publish`, only on a change (the call now, the count, or the model).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::Duration,
};

use kaava_ipc::{SessionId, SpyState, ToolNow};

use crate::agents::{
    Adapter,
    record::{Event, Model},
    tail::{Look, Tail},
};

/// How often a working tab's transcript is looked at.
pub const EVERY: Duration = Duration::from_secs(1);

/// Where a tab's state goes (the Spy's hub, to every `watch_spy` connection).
pub type Publish = Box<dyn Fn(SessionId, SpyState) + Send + Sync>;

struct Tab {
    agent: &'static dyn Adapter,
    home: PathBuf,
    conv: String,
    /// Its transcript, once found.
    tail: Option<Tail>,
    /// Calls made and not answered yet, in order (call id, what it is).
    open: Vec<(String, ToolNow)>,
    tools: u32,
    /// Working or waiting for its user: looked at every [`EVERY`].
    active: bool,
    /// One more read is owed (its turn ended, or it was just linked).
    owed: bool,
    /// The model its records last named.
    model: Option<Model>,
    last: Option<SpyState>,
}

#[derive(Default)]
struct State {
    tabs: HashMap<SessionId, Tab>,
    /// States to tell from the thread (an end's: never told on the caller's thread, which may
    /// hold the session map's lock that telling takes).
    outbox: Vec<(SessionId, SpyState)>,
    halted: bool,
}

pub struct CallSpy {
    state: Mutex<State>,
    wake: Condvar,
    publish: Publish,
}

impl CallSpy {
    pub fn new(publish: Publish) -> Arc<Self> {
        let spy = Arc::new(Self { state: Mutex::new(State::default()), wake: Condvar::new(), publish });
        let me = Arc::downgrade(&spy);
        let _ = std::thread::Builder::new().name("agent-calls".into()).spawn(move || run(&me));
        spy
    }

    /// Tab `id` is linked to `agent`'s conversation `conv` of home `home`: followed from now on (a new
    /// conversation, `/new`: from its own transcript).
    pub fn linked(&self, id: SessionId, agent: &'static dyn Adapter, home: &Path, conv: &str) {
        let mut s = self.state.lock().unwrap();
        if s.tabs.get(&id).is_some_and(|t| t.conv == conv) {
            return;
        }
        let active = s.tabs.get(&id).is_some_and(|t| t.active);
        s.tabs.insert(id, Tab { agent, home: home.to_path_buf(), conv: conv.to_string(), tail: None, open: Vec::new(), tools: 0, active, owed: true, model: None, last: None });
        self.wake.notify_all();
    }

    /// Tab `id`'s phase, by its adapter's rule: `busy` while it works or waits for its user.
    pub fn phase(&self, id: SessionId, busy: bool) {
        let mut s = self.state.lock().unwrap();
        if let Some(t) = s.tabs.get_mut(&id) {
            if t.active && !busy {
                t.owed = true; // its turn's end: the last calls' results
            }
            t.active = busy;
            self.wake.notify_all();
        }
    }

    /// Tab `id`'s agent ended (its process, or it left the shell): no call runs now; not followed.
    /// Told from the thread: the caller may hold the session map's lock.
    pub fn ended(&self, id: SessionId) {
        let mut s = self.state.lock().unwrap();
        if let Some(t) = s.tabs.remove(&id)
            && t.last.as_ref().is_some_and(|l| l.lead.tool.is_some() || l.lead.model.is_some())
        {
            let mut done = t.last.unwrap_or_default();
            // A shell it was typed in is no agent's now: no call, and no model of its.
            (done.lead.tool, done.lead.model, done.lead.effort) = (None, None, None);
            s.outbox.push((id, done));
            self.wake.notify_all();
        }
    }

    /// Tabs followed (a test's).
    pub fn tabs(&self) -> usize {
        self.state.lock().unwrap().tabs.len()
    }

    pub fn halt(&self) {
        self.state.lock().unwrap().halted = true;
        self.wake.notify_all();
    }
}

impl Drop for CallSpy {
    fn drop(&mut self) {
        self.state.get_mut().map(|s| s.halted = true).ok();
        self.wake.notify_all();
    }
}

fn run(me: &Weak<CallSpy>) {
    loop {
        let Some(spy) = me.upgrade() else { return };
        let mut s = spy.state.lock().unwrap();
        if s.halted {
            return;
        }
        let due: Vec<SessionId> = s.tabs.iter().filter(|(_, t)| t.active || t.owed).map(|(id, _)| *id).collect();
        if due.is_empty() && s.outbox.is_empty() {
            // Nothing works: asleep until a phase or a link wakes it (or the hub goes).
            drop(spy.wake.wait_timeout(s, Duration::from_secs(60)).unwrap());
            continue;
        }
        let mut out = std::mem::take(&mut s.outbox);
        for id in due {
            if let Some(t) = s.tabs.get_mut(&id)
                && let Some(state) = read(t)
            {
                out.push((id, state));
            }
        }
        drop(s);
        for (id, state) in out {
            (spy.publish)(id, state);
        }
        let s = spy.state.lock().unwrap();
        drop(spy.wake.wait_timeout(s, EVERY).unwrap());
    }
}

/// Reads tab `t`'s transcript if it grew; its new state if that changed.
fn read(t: &mut Tab) -> Option<SpyState> {
    t.owed = false;
    if t.tail.is_none() {
        let path = t.agent.transcript(&t.home, &t.conv, None)?;
        t.tail = Some(Tail::with_parser(path, t.agent.records(&t.conv)?));
    }
    let tail = t.tail.as_mut()?;
    let events = match tail.look() {
        Look::Same => Vec::new(),
        Look::Gone => {
            t.tail = None; // moved or not written yet: found again next time
            Vec::new()
        }
        Look::Changed(_) => {
            let batch = tail.read().ok()?;
            if batch.restarted {
                t.open.clear();
                t.tools = 0;
                t.model = None;
            }
            t.model = batch.model.or(t.model.take());
            batch.events
        }
    };
    // Nothing new is still read: a turn's end clears the call now even if its file did not grow.
    apply(t, &events);
    let mut state = SpyState::default();
    state.lead.tool = t.open.last().map(|(_, now)| now.clone());
    state.lead.tools = t.tools;
    if let Some(m) = t.model.clone().or_else(|| t.agent.model(&t.home, &t.conv)) {
        (state.lead.model, state.lead.effort) = (Some(m.id), m.effort);
    }
    if t.last.as_ref() == Some(&state) {
        return None;
    }
    t.last = Some(state.clone());
    Some(state)
}

/// Events into the open calls and the count. A call that an interrupt left unanswered stays open
/// until the turn's end clears it ([`CallSpy::phase`] owes a read; a call older than the newest
/// answered one is done).
fn apply(t: &mut Tab, events: &[Event]) {
    for e in events {
        match e {
            Event::ToolUse { id, name, target, at, .. } => {
                t.tools += 1;
                t.open.push((id.clone(), ToolNow { name: name.clone(), target: target.clone(), since: at.unwrap_or(0), waiting: None }));
            }
            Event::ToolResult { id, .. } => {
                if let Some(i) = t.open.iter().position(|(c, _)| c == id) {
                    // Answered: it, and any call before it that was never answered, are done.
                    t.open.drain(..=i);
                }
            }
            _ => {}
        }
    }
    if !t.active {
        t.open.clear(); // at its prompt nothing runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> Tab {
        Tab { agent: &crate::agents::codex::adapter::CODEX, home: PathBuf::new(), conv: "c".into(), tail: None, open: Vec::new(), tools: 0, active: true, owed: false, model: None, last: None }
    }

    fn call(id: &str, cmd: &str) -> Event {
        Event::ToolUse { id: id.into(), name: "exec_command".into(), target: Some(cmd.into()), sidechain: false, at: Some(5), agent: None, todos: None, background: None }
    }

    fn result(id: &str) -> Event {
        Event::ToolResult { id: id.into(), is_error: false, interrupted: false, sidechain: false, at: None, async_agent: None, agent: None, background_task: None }
    }

    /// The call it runs now is its newest unanswered one; an answer closes it and any older one
    /// left open; at its prompt nothing runs.
    #[test]
    fn the_call_now_is_the_newest_unanswered_and_none_at_its_prompt() {
        let mut t = tab();
        apply(&mut t, &[call("a", "git status"), result("a"), call("b", "cargo test")]);
        assert_eq!((t.open.last().map(|(_, n)| n.target.as_deref()), t.tools), (Some(Some("cargo test")), 2));
        apply(&mut t, &[call("c", "python calc.py"), result("c")]);
        assert!(t.open.is_empty(), "c answered: b, older and never answered, is done too");
        apply(&mut t, &[call("d", "npm run build")]);
        t.active = false;
        apply(&mut t, &[]);
        assert!(t.open.is_empty(), "at its prompt nothing runs");
        assert_eq!(t.tools, 4);
    }

    /// The recorded Codex CLI 0.179 turns (H-P1): read from a rollout, its commands are counted
    /// and the one running is named; a read with nothing new tells nothing.
    #[test]
    fn a_recorded_rollout_names_its_command_and_tells_only_changes() {
        let dir = tempfile::tempdir().unwrap();
        let day = dir.path().join("sessions").join("2026").join("12").join("20");
        std::fs::create_dir_all(&day).unwrap();
        let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/codex/recorded-0.179-turns.rollout")).unwrap();
        let first = src.lines().next().unwrap();
        let conv = serde_json::from_str::<serde_json::Value>(first).unwrap()["payload"]["id"].as_str().unwrap().to_string();
        let file = day.join(format!("rollout-2026-12-20T19-20-00-{conv}.jsonl"));
        // Up to its first command, unanswered.
        let lines: Vec<&str> = src.lines().collect();
        let upto = lines.iter().position(|l| l.contains("\"custom_tool_call\"") && l.contains("\"exec\"")).expect("a command in the recording");
        std::fs::write(&file, lines[..=upto].join("\n") + "\n").unwrap();
        let mut t = Tab { home: dir.path().to_path_buf(), conv: conv.clone(), ..tab() };
        let s = read(&mut t).expect("its first state");
        let now = s.lead.tool.expect("a command runs");
        assert_eq!(now.name, "exec_command");
        assert!(now.target.as_deref().is_some_and(|c| !c.is_empty()), "{now:?}");
        assert_eq!(s.lead.tools, 1);
        assert_eq!(read(&mut t), None, "nothing new: nothing told");
        // Found 2026-12-20 (m9c): its turn ends with nothing new written: the call is over anyway.
        let mut idle = Tab { home: t.home.clone(), conv: t.conv.clone(), ..tab() };
        assert!(read(&mut idle).is_some_and(|s| s.lead.tool.is_some()));
        idle.active = false;
        assert_eq!(read(&mut idle).map(|s| s.lead.tool), Some(None), "at its prompt nothing runs");
        // It grew by a line that changes nothing (its reasoning): read, still nothing told.
        let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
        std::io::Write::write_all(&mut f, b"{\"timestamp\":\"2026-12-20T19:20:01.000Z\",\"type\":\"response_item\",\"payload\":{\"type\":\"reasoning\",\"summary\":[]}}\n").unwrap();
        drop(f);
        assert_eq!(read(&mut t), None, "the same state: not told again");
        // The rest: every command answered by the turn's end.
        std::fs::write(&file, src.clone()).unwrap();
        t.active = false;
        let s = read(&mut t).expect("its turn's end");
        assert_eq!(s.lead.tool, None);
        assert!(s.lead.tools >= 1);
    }

    /// The model a rollout's newest turn names, with that turn's effort; another turn's context replaces both, and
    /// one that names none changes nothing. Grok's comes from its session's files.
    #[test]
    fn the_model_is_the_newest_turns() {
        let dir = tempfile::tempdir().unwrap();
        let conv = "01999999-1111-7222-8333-444444444444";
        let day = dir.path().join("sessions").join("2026").join("12").join("20");
        std::fs::create_dir_all(&day).unwrap();
        let file = day.join(format!("rollout-2026-12-20T19-20-00-{conv}.jsonl"));
        let line = |kind: &str, payload: serde_json::Value| format!("{}\n", serde_json::json!({ "timestamp": "2026-12-20T19:20:00.000Z", "type": kind, "payload": payload }));
        std::fs::write(&file, line("session_meta", serde_json::json!({ "id": conv, "cwd": "C:\\w", "model_provider": "openai" }))).unwrap();
        let mut t = Tab { home: dir.path().to_path_buf(), conv: conv.into(), ..tab() };
        let mut now = |more: String| {
            std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&file).unwrap(), more.as_bytes()).unwrap();
            read(&mut t);
            let lead = t.last.clone().unwrap().lead;
            (lead.model, lead.effort)
        };
        let is = |m: &str, e: Option<&str>| (Some(m.to_owned()), e.map(str::to_owned));
        assert_eq!(now(String::new()), (None, None), "a provider is no model");
        assert_eq!(now(line("turn_context", serde_json::json!({ "model": "model-a", "effort": "low" }))), is("model-a", Some("low")));
        assert_eq!(now(line("event_msg", serde_json::json!({ "type": "agent_message", "message": "model-x" }))), is("model-a", Some("low")));
        assert_eq!(now(line("turn_context", serde_json::json!({ "model": 5, "effort": "high" }))), is("model-a", Some("low")), "not a name");
        let two = line("turn_context", serde_json::json!({ "model": "model-b", "effort": "high" })) + &line("turn_context", serde_json::json!({ "model": "model-c", "effort": null }));
        assert_eq!(now(two), is("model-c", None), "an effort of another turn's");
    }

    /// Followed by link, woken by its phase, told at its end; nothing told for a tab not followed.
    #[test]
    fn a_tab_is_followed_from_its_link_until_its_end() {
        let told = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&told);
        let spy = CallSpy::new(Box::new(move |id, s| sink.lock().unwrap().push((id, s))));
        let dir = tempfile::tempdir().unwrap();
        spy.phase(7, true);
        assert_eq!(spy.tabs(), 0, "not linked: not followed");
        spy.linked(7, &crate::agents::codex::adapter::CODEX, dir.path(), "none-yet");
        spy.phase(7, true);
        assert_eq!(spy.tabs(), 1);
        spy.ended(7);
        assert_eq!(spy.tabs(), 0);
        assert!(told.lock().unwrap().is_empty(), "no rollout, no call: nothing to tell");
        // An end while a call runs: told nothing runs, from the spy's own thread, never the caller's.
        let caller = std::thread::current().id();
        let on = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&on);
        let spy2 = CallSpy::new(Box::new(move |id, s: SpyState| sink.lock().unwrap().push((id, s.lead.tool.is_none(), std::thread::current().id()))));
        {
            let mut st = spy2.state.lock().unwrap();
            let mut busy = SpyState::default();
            busy.lead.tool = Some(ToolNow { name: "exec_command".into(), target: None, since: 0, waiting: None });
            st.tabs.insert(8, Tab { last: Some(busy), active: false, ..tab() });
        }
        spy2.ended(8);
        let t0 = std::time::Instant::now();
        while on.lock().unwrap().is_empty() && t0.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let got = on.lock().unwrap().clone();
        assert_eq!(got.iter().map(|(id, none, _)| (*id, *none)).collect::<Vec<_>>(), [(8, true)]);
        assert_ne!(got[0].2, caller, "told from its own thread");
        spy.halt();
        spy2.halt();
    }
}
