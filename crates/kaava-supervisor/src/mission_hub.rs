//! Missions at work (kaava-native `docs/PLAN-next-stretch.md`, Step 2): the [`MissionBook`] fed
//! from the hook feed, the connections that watch it, and the title calls.
//!
//! - **Events:** the hub gives it every event it judged as a tab's own (D8); a lead's prompt, an
//!   agent's start and the turn's end move the book, and each event also ticks it (a turn past
//!   three minutes).
//! - **Title calls** run one at a time on a thread of their own (none while nothing waits), each
//!   [`TIMEOUT`] at most; a call that fails leaves the name the mission has.
//! - **Watchers** get every mission at once, then each change; nothing goes to the phone (the
//!   bridge refuses `watch_missions`).
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};

use kaava_ipc::{
    ServerMsg, SessionId,
    missions::{MissionInfo, TitleFrom as WireFrom},
};

use crate::{
    backlog::Backlog,
    hook_scan::Taken,
    mission_title,
    missions::{Effect, Mission, MissionBook, MissionId, TitleFrom},
};

/// A title call's time at most.
pub const TIMEOUT: Duration = Duration::from_secs(45);
/// Calls waiting at most (the oldest is dropped: its mission keeps its name).
const QUEUE_MAX: usize = 16;

/// Runs one title call: the instruction, whether it asks "same goal" too; Claude Code's stdout.
pub type Runner = dyn Fn(&str, bool) -> Option<String> + Send + Sync;

struct Job {
    mission: MissionId,
    prompt: Box<str>,
    before: Option<(MissionId, String)>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    working: bool,
}

pub struct MissionHub {
    me: Weak<MissionHub>,
    book: Mutex<MissionBook>,
    watchers: Mutex<Vec<Arc<Backlog>>>,
    queue: Mutex<Queue>,
    runner: Box<Runner>,
    /// Where missions are kept (`mission_store`), once the supervisor has its state.
    store: OnceLock<Arc<crate::state::Store>>,
}

fn lk<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl MissionHub {
    pub fn new(titles: bool, runner: Box<Runner>) -> Arc<Self> {
        Arc::new_cyclic(|me| MissionHub { me: me.clone(), book: Mutex::new(MissionBook::new(titles)), watchers: Mutex::default(), queue: Mutex::default(), runner, store: OnceLock::new() })
    }

    /// The missions kept in `store`, read back (before any event), and from now on each change
    /// kept there.
    pub fn load(&self, store: &Arc<crate::state::Store>) {
        if self.store.set(Arc::clone(store)).is_err() {
            return;
        }
        match store.exec(crate::mission_store::load) {
            Ok(kept) => lk(&self.book).restore(kept),
            Err(e) => eprintln!("the missions could not be read ({e:#}); none is listed"),
        }
    }

    /// Hands mission `id`'s change (or its removal) to the state thread.
    fn keep(&self, id: MissionId, gone: bool) {
        let Some(store) = self.store.get() else { return };
        let m = if gone { None } else { lk(&self.book).get(id).cloned() };
        store.submit(move |db| {
            let r = match &m {
                Some(m) => crate::mission_store::save(db, m),
                None => crate::mission_store::delete(db, id),
            };
            if let Err(e) = r {
                eprintln!("a mission was not kept: {e:#}");
            }
        });
    }

    /// The setting [`kaava_ipc::missions::TITLES_SETTING`]: name new missions with the model.
    pub fn set_titles(&self, on: bool) {
        lk(&self.book).model = on;
    }

    /// One event the hook hub judged as tab `tab`'s own.
    pub fn event(&self, tab: SessionId, t: &Taken, now: u64) {
        let lead = t.signal.agent_id.is_none();
        let conv = t.signal.claude_session.as_deref().filter(|_| lead);
        let fx = {
            let mut b = lk(&self.book);
            let mut fx = match t.signal.event.as_str() {
                "UserPromptSubmit" if lead => {
                    b.context(tab, t.cwd.as_deref().and_then(branch_of), None);
                    b.prompt(tab, t.prompt.as_deref().unwrap_or(""), now)
                }
                "SubagentStart" => b.agent_started(tab, now),
                "Stop" if lead => b.stop(tab, now),
                "SessionEnd" => b.stop(tab, now),
                _ => Vec::new(),
            };
            // A resumed tab (a new session id, the same conversation) is in its mission again;
            // a mission this event made has the conversation. (No lead event before it places a
            // turn, so its next turn joins the mission.)
            if let Some(c) = conv {
                fx.extend(b.conversation(tab, c));
            }
            fx.extend(b.tick(now));
            let mut seen = Vec::new();
            fx.retain(|e| !seen.contains(e) && {
                seen.push(e.clone());
                true
            });
            fx
        };
        self.act(fx);
    }

    /// The tab ended: the book forgets its open turn (its missions stay).
    pub fn tab_gone(&self, tab: SessionId) {
        lk(&self.book).tab_gone(tab);
    }

    /// A connection's `watch_missions`: every mission now, then each change.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        let all: Vec<MissionInfo> = lk(&self.book).list().into_iter().map(info).collect();
        for m in all {
            backlog.send(ServerMsg::Mission(m));
        }
        let mut w = lk(&self.watchers);
        w.retain(|b| !b.is_finished());
        w.push(Arc::clone(backlog));
    }

    pub fn rename(&self, id: MissionId, title: &str) {
        let fx = lk(&self.book).rename(id, title);
        self.act(fx);
    }

    pub fn merge(&self, from: MissionId, into: MissionId) {
        let fx = lk(&self.book).merge(from, into);
        self.act(fx);
    }

    pub fn split(&self, tab: SessionId, now: u64) {
        let fx = lk(&self.book).split_here(tab, now);
        self.act(fx);
    }

    /// Every mission now (tests, and a later `list_missions`).
    pub fn list(&self) -> Vec<MissionInfo> {
        lk(&self.book).list().into_iter().map(info).collect()
    }

    fn act(&self, fx: Vec<Effect>) {
        let mut out = Vec::new();
        for e in fx {
            match e {
                Effect::Changed(id) => {
                    let m = lk(&self.book).get(id).map(info);
                    if let Some(m) = m {
                        out.push(ServerMsg::Mission(m));
                        self.keep(id, false);
                    }
                }
                Effect::Removed(id) => {
                    out.push(ServerMsg::MissionGone { id });
                    self.keep(id, true);
                }
                Effect::Name { mission, prompt, before } => self.enqueue(Job { mission, prompt, before }),
            }
        }
        if out.is_empty() {
            return;
        }
        let mut w = lk(&self.watchers);
        w.retain(|b| !b.is_finished());
        for b in w.iter() {
            for m in &out {
                b.send(m.clone());
            }
        }
    }

    fn enqueue(&self, job: Job) {
        let mut q = lk(&self.queue);
        if q.jobs.len() >= QUEUE_MAX
            && let Some(old) = q.jobs.pop_front()
        {
            let fx = lk(&self.book).name_failed(old.mission);
            drop(q);
            self.act(fx);
            q = lk(&self.queue);
        }
        q.jobs.push_back(job);
        if !q.working {
            q.working = true;
            let me = self.me.clone();
            let _ = std::thread::Builder::new().name("mission-titles".into()).spawn(move || work(me));
        }
    }
}

/// The title worker: one call at a time until nothing waits.
fn work(me: Weak<MissionHub>) {
    loop {
        let Some(hub) = me.upgrade() else { return };
        let job = {
            let mut q = lk(&hub.queue);
            match q.jobs.pop_front() {
                Some(j) => j,
                None => {
                    q.working = false;
                    return;
                }
            }
        };
        let instruction = mission_title::instruction(&job.prompt, job.before.as_ref().map(|b| b.1.as_str()));
        drop(job.prompt);
        let verdict = (hub.runner)(&instruction, job.before.is_some()).as_deref().and_then(mission_title::read);
        let fx = {
            let mut b = lk(&hub.book);
            match verdict {
                Some(v) => b.named(job.mission, v),
                None => b.name_failed(job.mission),
            }
        };
        hub.act(fx);
    }
}

fn info(m: &Mission) -> MissionInfo {
    MissionInfo {
        id: m.id,
        title: m.title.clone(),
        title_from: match m.title_from {
            TitleFrom::Prompt => WireFrom::Prompt,
            TitleFrom::Branch => WireFrom::Branch,
            TitleFrom::Plan => WireFrom::Plan,
            TitleFrom::Model => WireFrom::Model,
            TitleFrom::User => WireFrom::User,
        },
        leads: m.leads.clone(),
        started_at: m.started_at,
        last_at: m.last_at,
        turns: m.turns,
        agents: m.agents,
        naming: m.naming,
    }
}

/// The branch checked out in `cwd`'s repository (`.git/HEAD`, or a worktree's `gitdir:`), found
/// by walking up at most 32 folders. `None`: no repository, or a detached head.
pub fn branch_of(cwd: &str) -> Option<String> {
    let mut dir = Some(std::path::Path::new(cwd));
    for _ in 0..32 {
        let d = dir?;
        let git = d.join(".git");
        let head = if git.is_dir() {
            git.join("HEAD")
        } else if git.is_file() {
            let text = std::fs::read_to_string(&git).ok()?;
            let to = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
            let to = std::path::Path::new(to);
            let to = if to.is_absolute() { to.to_path_buf() } else { d.join(to) };
            to.join("HEAD")
        } else {
            dir = d.parent();
            continue;
        };
        let text = std::fs::read_to_string(head).ok()?;
        return text.trim().strip_prefix("ref: refs/heads/").map(str::to_string).filter(|b| !b.is_empty());
    }
    None
}

/// The real call: Claude Code in print mode under the user's own login, from a scratch folder,
/// with no window, no hooks, no tools, nothing saved ([`mission_title::args`]). `None` on any
/// failure or past [`TIMEOUT`].
pub fn claude_runner() -> Box<Runner> {
    Box::new(|instruction: &str, with_same: bool| run_claude(instruction, with_same))
}

fn run_claude(instruction: &str, with_same: bool) -> Option<String> {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    let path = std::env::var_os("PATH").unwrap_or_default();
    let over = std::env::var_os("KAAVA_CLAUDE_PATH").filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    let exe = crate::programs::resolve_claude(&path, over.as_deref())?;
    let dir = std::env::temp_dir().join("kaava-mission-titles");
    std::fs::create_dir_all(&dir).ok()?;
    let mut cmd = Command::new(exe);
    cmd.args(mission_title::args(with_same, Some(&format!("{}@kaava", mission_title::PLUGIN))))
        .current_dir(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (k, v) in mission_title::ENV_SET {
        cmd.env(k, v);
    }
    for k in mission_title::ENV_REMOVE {
        cmd.env_remove(k);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(instruction.as_bytes());
    }
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.by_ref().take(256 * 1024).read_to_end(&mut out);
        out
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let out = reader.join().ok()?;
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaava_ipc::HookSignal;

    fn ev(event: &str, agent: Option<&str>, prompt: Option<&str>) -> Taken {
        Taken { signal: HookSignal { event: event.into(), agent_id: agent.map(Into::into), ..Default::default() }, prompt: prompt.map(Into::into), ..Default::default() }
    }

    fn wait_until(mut f: impl FnMut() -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn a_turn_with_an_agent_is_named_by_the_runner_and_the_prompt_is_what_it_was_shown() {
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let s2 = Arc::clone(&seen);
        let hub = MissionHub::new(
            true,
            Box::new(move |instr: &str, _| {
                s2.lock().unwrap().push(instr.to_string());
                Some(serde_json::json!({ "is_error": false, "result": "", "structured_output": { "title": "Resume after restart" } }).to_string())
            }),
        );
        hub.event(1, &ev("UserPromptSubmit", None, Some("make kaava come back after windows updates")), 0);
        assert!(hub.list().is_empty(), "a prompt alone is no mission");
        hub.event(1, &ev("SubagentStart", Some("a1"), None), 10);
        assert!(wait_until(|| hub.list().first().is_some_and(|m| m.title == "Resume after restart" && !m.naming)));
        let m = &hub.list()[0];
        assert_eq!((m.title_from, m.agents, m.leads.clone()), (WireFrom::Model, 1, vec![1]));
        assert!(seen.lock().unwrap()[0].contains("make kaava come back after windows updates"));
    }

    #[test]
    fn a_failed_call_keeps_the_prompts_first_line_and_an_agents_turn_alone_is_never_a_lead_prompt() {
        let hub = MissionHub::new(true, Box::new(|_: &str, _| None));
        // An agent's own prompt event (agent_id set) opens no turn.
        hub.event(1, &ev("UserPromptSubmit", Some("a1"), Some("agent text")), 0);
        hub.event(1, &ev("UserPromptSubmit", None, Some("Fix the installer\nand more")), 1);
        hub.event(1, &ev("SubagentStart", Some("a1"), None), 2);
        assert!(wait_until(|| hub.list().first().is_some_and(|m| !m.naming)));
        let m = &hub.list()[0];
        assert_eq!((m.title.as_str(), m.title_from), ("Fix the installer", WireFrom::Prompt));
    }

    /// Kept across a restart: a hub on the same store lists the missions as they were (renamed
    /// title, merged one gone), with no leads, and a new mission takes the next id; the title is
    /// never in the files in the clear.
    #[test]
    fn missions_come_back_after_a_restart_without_their_tabs() {
        const MARKER: &str = "Zyxwvut marker title";
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(crate::state::Store::open(dir.path()).unwrap());
        let hub = MissionHub::new(false, Box::new(|_: &str, _| None));
        hub.load(&store);
        for tab in [1, 2, 3] {
            hub.event(tab, &ev("UserPromptSubmit", None, Some("t")), 0);
            hub.event(tab, &ev("SubagentStart", Some("a"), None), 1);
        }
        let ids: Vec<u32> = { let mut v: Vec<u32> = hub.list().iter().map(|m| m.id).collect(); v.sort(); v };
        hub.rename(ids[0], MARKER);
        hub.merge(ids[1], ids[2]);
        store.exec(|_| Ok(())).unwrap();
        for name in ["state.db", "state.db-wal", "state.db-shm"] {
            let bytes = std::fs::read(dir.path().join(name)).unwrap_or_default();
            assert!(memchr::memmem::find(&bytes, MARKER.as_bytes()).is_none(), "the title is in {name} in the clear");
        }
        let again = MissionHub::new(false, Box::new(|_: &str, _| None));
        again.load(&store);
        let mut back = again.list();
        back.sort_by_key(|m| m.id);
        assert_eq!(back.iter().map(|m| (m.id, m.title.as_str(), m.leads.is_empty())).collect::<Vec<_>>(), [(ids[0], MARKER, true), (ids[2], "t", true)]);
        assert_eq!(back[0].title_from, WireFrom::User);
        again.event(7, &ev("UserPromptSubmit", None, Some("new")), 5);
        again.event(7, &ev("SubagentStart", Some("a"), None), 6);
        assert_eq!(again.list().iter().map(|m| m.id).max(), Some(ids[2] + 1), "ids go on from the kept ones");
    }

    /// 2026-12-21 (the Missions gap): a tab resumed after a restart (a new session id, the same
    /// Claude conversation) is a lead of its mission again from its first event, through the
    /// store; another conversation's tab is not; the conversation id is not in the clear.
    #[test]
    fn a_tab_resumed_after_a_restart_rejoins_its_mission_by_its_conversation() {
        const CONV: &str = "5f0c7c1e-resumed-conversation";
        let with = |event: &str, agent: Option<&str>, prompt: Option<&str>, conv: &str| {
            let mut t = ev(event, agent, prompt);
            t.signal.claude_session = Some(conv.into());
            t
        };
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(crate::state::Store::open(dir.path()).unwrap());
        let hub = MissionHub::new(false, Box::new(|_: &str, _| None));
        hub.load(&store);
        hub.event(1, &with("UserPromptSubmit", None, Some("fix the login"), CONV), 0);
        hub.event(1, &with("SubagentStart", Some("a"), None, CONV), 1);
        let id = hub.list()[0].id;
        store.exec(|_| Ok(())).unwrap();
        for name in ["state.db", "state.db-wal"] {
            let bytes = std::fs::read(dir.path().join(name)).unwrap_or_default();
            assert!(memchr::memmem::find(&bytes, CONV.as_bytes()).is_none(), "the conversation is in {name} in the clear");
        }
        let again = MissionHub::new(false, Box::new(|_: &str, _| None));
        again.load(&store);
        assert!(again.list()[0].leads.is_empty());
        again.event(9, &with("SessionStart", None, None, "another-conversation"), 5);
        again.event(7, &with("SessionStart", None, None, CONV), 6);
        let back = again.list();
        assert_eq!(back.iter().map(|m| (m.id, m.leads.clone())).collect::<Vec<_>>(), [(id, vec![7])]);
    }

    #[test]
    fn titles_off_never_calls_the_runner() {
        let called = Arc::new(Mutex::new(false));
        let c2 = Arc::clone(&called);
        let hub = MissionHub::new(
            false,
            Box::new(move |_: &str, _| {
                *c2.lock().unwrap() = true;
                None
            }),
        );
        hub.event(1, &ev("UserPromptSubmit", None, Some("x")), 0);
        hub.event(1, &ev("SubagentStart", Some("a"), None), 1);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(hub.list().len(), 1);
        assert!(!*called.lock().unwrap());
    }

    #[test]
    fn a_watcher_is_sent_every_mission_then_each_change_and_a_merge_says_gone() {
        let hub = MissionHub::new(false, Box::new(|_: &str, _| None));
        for tab in [1, 2] {
            hub.event(tab, &ev("UserPromptSubmit", None, Some("t")), 0);
            hub.event(tab, &ev("SubagentStart", Some("a"), None), 1);
        }
        let b = Arc::new(Backlog::new(1024, 512));
        hub.watch(&b);
        let ids: Vec<u32> = hub.list().iter().map(|m| m.id).collect();
        hub.merge(ids[0], ids[1]);
        let sent: Vec<serde_json::Value> = b.take_control().iter().map(|m| serde_json::from_str(m).unwrap()).collect();
        let missions = sent.iter().filter(|m| m["type"] == "mission").count();
        assert_eq!(missions, 3, "two at once and the merged one: {sent:?}");
        assert!(sent.iter().any(|m| m["type"] == "mission_gone" && m["id"] == ids[0]), "{sent:?}");
    }

    #[test]
    fn the_branch_is_read_from_head_and_from_a_worktrees_gitdir() {
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/missions\n").unwrap();
        assert_eq!(branch_of(repo.join("src/deep").to_str().unwrap()).as_deref(), Some("missions"));
        let wt = d.path().join("wt");
        let wt_git = d.path().join("repo/.git/worktrees/wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&wt_git).unwrap();
        std::fs::write(wt_git.join("HEAD"), "ref: refs/heads/next-stretch\n").unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", wt_git.display())).unwrap();
        assert_eq!(branch_of(wt.to_str().unwrap()).as_deref(), Some("next-stretch"));
        std::fs::write(repo.join(".git/HEAD"), "0123abcd\n").unwrap();
        assert_eq!(branch_of(repo.to_str().unwrap()), None, "detached");
        assert_eq!(branch_of(d.path().to_str().unwrap()), None);
    }
}
