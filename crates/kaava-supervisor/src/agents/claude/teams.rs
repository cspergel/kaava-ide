//! Claude Code's agent teams, when the user runs them (the controller plan, M3.1; the Chief of
//! Staff plan, decision 10): each live team's members and shared task list, read **read-only** from
//! Claude's folder and sent to the `watch_agent_teams` connections ([`kaava_ipc::agent_teams`]).
//!
//! - **Never written:** the files are opened to read (shared, never locked), never created,
//!   renamed or deleted. Kaava never turns agent teams on.
//! - **The format is assumed, to confirm by recording** (`tests/fixtures/agent-teams-assumed/`):
//!   `teams/<team>/config.json` (`leadSessionId`, `members[].name`, `members[].agentType`; the lead
//!   is `team-lead`) and `tasks/<team>/<id>.json` (`id`, `subject`, `status`, `owner`,
//!   `blockedBy`). Unknown fields are ignored; a file that can't be read is named
//!   ([`AgentTeam::bad`]), never a crash; a task with no id is dropped and counted.
//! - **Live teams only:** a team is listed while its `config.json` is there (Claude deletes it when
//!   the lead's session ends); its tasks folder alone is not a running team.
//! - **Present-only:** while Claude's `teams` folder is missing nothing is watched and no thread
//!   runs; each `watch_agent_teams` looks again.
//! - **No idle cost, non-recursive:** `repo::fs_watch` watches, each on one folder's own entries:
//!   `teams\` and `tasks\` (folders only: a team appearing), and each live team's `teams\<team>\`
//!   (only `config.json` wakes) and `tasks\<team>\` (only `.json` names wake). One hub thread
//!   waits with no deadline while no read is due.
//! - **Its lead:** the Kaava tab whose linked conversation is the config's `leadSessionId`, or whose
//!   team name is `session-<first 8 of its conversation id>` (the Spy plan's reading of the docs).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant, UNIX_EPOCH},
};

use kaava_ipc::{
    ServerMsg, SessionId,
    agent_teams::{AgentTeam, MAX_AGENT_TEAMS, MAX_TEAM_BAD, MAX_TEAM_MEMBERS, MAX_TEAM_TASKS, MAX_TEAM_TEXT, TeamBadFile, TeamMember, TeamTask, TeamTaskStatus},
};
use serde_json::Value;

use crate::{
    backlog::Backlog,
    repo::fs_watch::{FsWatcher, Options, WatchId},
};

/// From a change to its read.
pub const DEBOUNCE: Duration = Duration::from_millis(250);
/// The largest file read; a bigger one is named bad.
pub const FILE_MAX: u64 = 256 * 1024;
/// The lead's own member name (not a teammate).
pub const LEAD_NAME: &str = "team-lead";

/// A Kaava tab and its linked conversation's id.
pub type Link = (SessionId, String);

fn text(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    (!s.is_empty()).then(|| s.chars().take(MAX_TEAM_TEXT).collect())
}

fn bad(file: String, why: impl Into<String>) -> TeamBadFile {
    TeamBadFile { file, why: why.into() }
}

/// A file read whole as JSON, or why not.
fn read_json(path: &Path) -> Result<Value, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("can't be read ({})", e.kind()))?;
    if meta.len() > FILE_MAX {
        return Err(format!("too big ({} bytes)", meta.len()));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("can't be read ({})", e.kind()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("not JSON: line {}, column {}", e.line(), e.column()))
}

/// One task file's value as a task (`None`: it has no id).
pub fn parse_task(v: &Value) -> Option<TeamTask> {
    let id = text(v.get("id")?)?;
    let status = match v.get("status").and_then(Value::as_str) {
        Some("pending") => TeamTaskStatus::Pending,
        Some("in_progress") => TeamTaskStatus::InProgress,
        Some("completed") => TeamTaskStatus::Completed,
        _ => TeamTaskStatus::Unknown,
    };
    let subject = v.get("subject").or_else(|| v.get("title")).and_then(text);
    let owner = v.get("owner").and_then(text);
    let blocked_by = v.get("blockedBy").and_then(Value::as_array).map(|a| a.iter().filter_map(text).take(MAX_TEAM_TASKS).collect()).unwrap_or_default();
    Some(TeamTask { id, subject, status, owner, blocked_by })
}

/// A config's teammates (the lead left out) and its lead's conversation id.
pub fn parse_config(v: &Value) -> (Vec<TeamMember>, Option<String>) {
    let members = v
        .get("members")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|m| {
                    let name = text(m.get("name")?)?;
                    (name != LEAD_NAME).then(|| TeamMember { name, agent_type: m.get("agentType").and_then(text) })
                })
                .take(MAX_TEAM_MEMBERS)
                .collect()
        })
        .unwrap_or_default();
    (members, v.get("leadSessionId").and_then(text))
}

/// Orders ids as numbers where both are (`2` before `10`), else as text.
fn by_id(a: &TeamTask, b: &TeamTask) -> std::cmp::Ordering {
    match (a.id.parse::<u64>(), b.id.parse::<u64>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        _ => a.id.cmp(&b.id),
    }
}

/// The tab leading team `name` (its config's lead `lead`), from Kaava's linked tabs.
pub fn lead_of(name: &str, lead: Option<&str>, links: &[Link]) -> Option<SessionId> {
    links
        .iter()
        .find(|(_, conv)| lead.is_some_and(|l| l.eq_ignore_ascii_case(conv)))
        .or_else(|| links.iter().find(|(_, conv)| conv.len() >= 8 && conv.is_char_boundary(8) && name.eq_ignore_ascii_case(&format!("session-{}", &conv[..8]))))
        .map(|(id, _)| *id)
}

/// The live teams' names in `dir` (Claude's folder), newest config first, at most
/// [`MAX_AGENT_TEAMS`].
pub fn live_teams(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir.join("teams")) else { return Vec::new() };
    let mut found: Vec<(u64, String)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let meta = std::fs::metadata(e.path().join("config.json")).ok().filter(std::fs::Metadata::is_file)?;
            let at = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
            Some((at, name))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().take(MAX_AGENT_TEAMS).map(|(_, n)| n).collect()
}

/// Team `name` read from `dir` (Claude's folder), whole.
pub fn read_team(dir: &Path, name: &str, links: &[Link], now_ms: u64) -> AgentTeam {
    let mut team = AgentTeam { name: name.to_owned(), session_id: None, members: Vec::new(), tasks: Vec::new(), dropped: 0, bad: Vec::new(), read_at: now_ms };
    let mut lead = None;
    match read_json(&dir.join("teams").join(name).join("config.json")) {
        Ok(v) => {
            let (members, l) = parse_config(&v);
            team.members = members;
            lead = l;
        }
        Err(why) => team.bad.push(bad(format!("teams/{name}/config.json"), why)),
    }
    team.session_id = lead_of(name, lead.as_deref(), links);
    let Ok(entries) = std::fs::read_dir(dir.join("tasks").join(name)) else { return team };
    let mut files: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_task_file(n))
        .collect();
    files.sort();
    for file in files {
        match read_json(&dir.join("tasks").join(name).join(&file)) {
            Ok(v) => match parse_task(&v) {
                Some(t) if team.tasks.len() < MAX_TEAM_TASKS => team.tasks.push(t),
                _ => team.dropped += 1,
            },
            Err(why) => {
                if team.bad.len() < MAX_TEAM_BAD {
                    team.bad.push(bad(format!("tasks/{name}/{file}"), why));
                } else {
                    team.dropped += 1;
                }
            }
        }
    }
    team.tasks.sort_by(by_id);
    team
}

/// A task file's name: `<something>.json`, not a dot file (`.lock`, `.highwatermark`).
fn is_task_file(name: &str) -> bool {
    !name.starts_with('.') && name.len() > 5 && name.get(name.len() - 5..).is_some_and(|e| e.eq_ignore_ascii_case(".json"))
}

/// Every live team in `dir`.
pub fn read_teams(dir: &Path, links: &[Link], now_ms: u64) -> Vec<AgentTeam> {
    live_teams(dir).iter().map(|n| read_team(dir, n, links, now_ms)).collect()
}

/// Where Claude's folder is, and Kaava's linked tabs, asked at each read.
pub type DirFn = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;
pub type LinksFn = Arc<dyn Fn() -> Vec<Link> + Send + Sync>;

#[derive(Default)]
struct HubState {
    listeners: Vec<Arc<Backlog>>,
    due: Option<Instant>,
    thread: bool,
    stop: bool,
    /// The folders watched (by path), each with its watch.
    watches: HashMap<PathBuf, WatchId>,
    /// The last teams sent (their `read_at` zeroed, to compare).
    last: Option<Vec<AgentTeam>>,
    reads: u64,
}

/// The agent teams' watch (see the module docs). One per server.
pub struct TeamsHub {
    me: Weak<TeamsHub>,
    st: Mutex<HubState>,
    wake: Condvar,
    fs: OnceLock<Arc<FsWatcher>>,
    dir: DirFn,
    links: LinksFn,
}

fn msg(teams: &[AgentTeam]) -> ServerMsg {
    ServerMsg::AgentTeams { teams: teams.to_vec() }
}

impl TeamsHub {
    pub fn new(dir: DirFn, links: LinksFn) -> Arc<Self> {
        Arc::new_cyclic(|me| TeamsHub { me: me.clone(), st: Mutex::default(), wake: Condvar::new(), fs: OnceLock::new(), dir, links })
    }

    fn fs(&self) -> &Arc<FsWatcher> {
        self.fs.get_or_init(|| Arc::new(FsWatcher::named("fs-watch-teams")))
    }

    /// `backlog` watches the agent teams from now on: told what is known at once, and each change.
    /// With Claude's `teams` folder missing it is told there are none, and nothing runs.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        let mut st = self.st.lock().unwrap();
        st.listeners.retain(|b| !b.is_finished());
        if !st.listeners.iter().any(|b| Arc::ptr_eq(b, backlog)) {
            st.listeners.push(Arc::clone(backlog));
        }
        let present = (self.dir)().is_some_and(|d| d.join("teams").is_dir());
        if !present && !st.thread {
            backlog.send(msg(&[]));
            return;
        }
        if let Some(last) = &st.last {
            backlog.send(msg(last));
        }
        // Read again now: the tab a team's lead is may have linked since.
        st.due = Some(Instant::now());
        // A thread told to stop by the last unwatch, and not gone yet, goes on.
        st.stop = false;
        if !st.thread {
            st.thread = true;
            let me = self.me.clone();
            let spawned = std::thread::Builder::new().name("agent-teams".into()).spawn(move || {
                if let Some(hub) = me.upgrade() {
                    hub.run();
                }
            });
            if spawned.is_err() {
                st.thread = false;
            }
        }
        drop(st);
        self.wake.notify_one();
    }

    /// `backlog` no longer watches; the last watcher gone, every watch stops and the thread ends.
    pub fn unwatch(&self, backlog: &Arc<Backlog>) {
        let gone = {
            let mut st = self.st.lock().unwrap();
            st.listeners.retain(|b| !Arc::ptr_eq(b, backlog) && !b.is_finished());
            if !st.listeners.is_empty() {
                return;
            }
            st.stop = true;
            st.due = None;
            st.last = None;
            std::mem::take(&mut st.watches)
        };
        self.wake.notify_one();
        if let Some(fs) = self.fs.get() {
            for (_, id) in gone {
                fs.remove(id);
            }
        }
    }

    /// A watched folder changed: a read is due (no sooner than [`DEBOUNCE`] after the first change).
    fn changed(&self) {
        let mut st = self.st.lock().unwrap();
        if st.stop {
            return;
        }
        if st.due.is_none() {
            st.due = Some(Instant::now() + DEBOUNCE);
            drop(st);
            self.wake.notify_one();
        }
    }

    fn run(&self) {
        let mut st = self.st.lock().unwrap();
        loop {
            if st.stop {
                st.thread = false;
                return;
            }
            match st.due {
                None => st = self.wake.wait(st).unwrap(),
                Some(at) if at > Instant::now() => st = self.wake.wait_timeout(st, at - Instant::now()).unwrap().0,
                Some(_) => {
                    st.due = None;
                    drop(st);
                    self.read();
                    st = self.st.lock().unwrap();
                }
            }
        }
    }

    /// Reads every live team, makes the watches match, and tells the watchers if anything changed.
    fn read(&self) {
        let dir = (self.dir)();
        let now = crate::agents::clock::now_ms();
        let teams = dir.as_deref().map(|d| read_teams(d, &(self.links)(), now)).unwrap_or_default();
        let want = dir.as_deref().map(|d| wanted(d, &teams)).unwrap_or_default();
        self.sync_watches(want);
        let plain: Vec<AgentTeam> = teams.iter().cloned().map(|mut t| {
            t.read_at = 0;
            t
        }).collect();
        let listeners = {
            let mut st = self.st.lock().unwrap();
            st.reads += 1;
            if st.stop || st.last.as_ref() == Some(&plain) {
                return;
            }
            st.last = Some(plain);
            st.listeners.retain(|b| !b.is_finished());
            st.listeners.clone()
        };
        for b in listeners {
            b.send(msg(&teams));
        }
    }

    fn sync_watches(&self, want: Vec<(PathBuf, Kind)>) {
        let fs = self.fs();
        let (old, keep): (Vec<WatchId>, Vec<(PathBuf, Kind)>) = {
            let mut st = self.st.lock().unwrap();
            if st.stop {
                return;
            }
            let wanted: Vec<&PathBuf> = want.iter().map(|(p, _)| p).collect();
            let stale: Vec<PathBuf> = st.watches.keys().filter(|p| !wanted.contains(p)).cloned().collect();
            let old = stale.iter().filter_map(|p| st.watches.remove(p)).collect();
            (old, want.into_iter().filter(|(p, _)| !st.watches.contains_key(p)).collect())
        };
        for id in old {
            fs.remove(id);
        }
        for (path, kind) in keep {
            let me = self.me.clone();
            let opts = Options { recursive: false, buffer: Some(16 * 1024), folders_only: kind == Kind::Folders };
            let classify: crate::repo::fs_watch::Classify = match kind {
                Kind::Folders => Box::new(|_| 1),
                Kind::Config => Box::new(|p: &str| u32::from(p.eq_ignore_ascii_case("config.json"))),
                Kind::Tasks => Box::new(|p: &str| u32::from(is_task_file(p))),
            };
            let on_change: crate::repo::fs_watch::OnChange = Box::new(move |_| {
                if let Some(hub) = me.upgrade() {
                    hub.changed();
                }
            });
            if let Ok(id) = fs.add_with(&path, opts, classify, on_change) {
                let mut st = self.st.lock().unwrap();
                if st.stop {
                    drop(st);
                    fs.remove(id);
                } else {
                    st.watches.insert(path, id);
                }
            }
        }
    }

    /// Reads done (tests: none while idle).
    pub fn reads(&self) -> u64 {
        self.st.lock().unwrap().reads
    }

    /// Folders watched (tests).
    pub fn watches(&self) -> usize {
        self.st.lock().unwrap().watches.len()
    }

    /// Whether the hub's thread runs (tests: not while the folder is missing).
    pub fn running(&self) -> bool {
        self.st.lock().unwrap().thread
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A folder's subfolders appearing or going.
    Folders,
    /// A team's own folder: only `config.json`.
    Config,
    /// A team's tasks: only task files.
    Tasks,
}

/// The folders to watch for `teams` in `dir`: none while `teams\` is missing.
fn wanted(dir: &Path, teams: &[AgentTeam]) -> Vec<(PathBuf, Kind)> {
    let root = dir.join("teams");
    if !root.is_dir() {
        return Vec::new();
    }
    let mut want = vec![(root.clone(), Kind::Folders)];
    let tasks = dir.join("tasks");
    if tasks.is_dir() {
        want.push((tasks.clone(), Kind::Folders));
    }
    for t in teams {
        want.push((root.join(&t.name), Kind::Config));
        let own = tasks.join(&t.name);
        if own.is_dir() {
            want.push((own, Kind::Tasks));
        }
    }
    want
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/agent-teams-assumed");
    const LEAD: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";

    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                copy(&e.path(), &to.join(e.file_name()));
            } else {
                std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }

    fn teams_of(b: &Backlog) -> Vec<Value> {
        b.take_control().iter().map(|s| serde_json::from_str::<Value>(s).unwrap()).filter(|v| v["type"] == "agent_teams").collect()
    }

    fn next(b: &Backlog) -> Value {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(v) = teams_of(b).pop() {
                return v;
            }
            assert!(Instant::now() < until, "no agent_teams in 5 s");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The assumed fixture (to confirm by recording): teammates without the lead, the tasks in id
    /// order with their status, owner and waits, the unknown status kept as unknown, the cut-short
    /// file named (never a crash), the dot files no tasks, and the lead's tab by its conversation.
    #[test]
    fn the_assumed_fixture_reads_defensively() {
        let dir = Path::new(FIXTURE);
        let teams = read_teams(dir, &[(4, "other".into()), (7, LEAD.into())], 9);
        assert_eq!(teams.len(), 1);
        let t = &teams[0];
        assert_eq!((t.name.as_str(), t.session_id, t.read_at), ("kaava-demo", Some(7), 9));
        assert_eq!(t.members.iter().map(|m| (m.name.as_str(), m.agent_type.as_deref())).collect::<Vec<_>>(), [("researcher", Some("general-purpose")), ("api-worker", Some("general-purpose"))]);
        let tasks: Vec<_> = t.tasks.iter().map(|x| (x.id.as_str(), x.status, x.owner.as_deref(), x.blocked_by.clone())).collect();
        assert_eq!(
            tasks,
            [
                ("1", TeamTaskStatus::Completed, Some("researcher"), vec![]),
                ("2", TeamTaskStatus::InProgress, Some("api-worker"), vec!["1".to_owned()]),
                ("3", TeamTaskStatus::Pending, None, vec!["2".to_owned()]),
                ("5", TeamTaskStatus::Unknown, Some("researcher"), vec![]),
            ]
        );
        assert_eq!(t.tasks[1].subject.as_deref(), Some("Build the offline API"));
        assert_eq!(t.bad.len(), 1);
        assert_eq!(t.bad[0].file, "tasks/kaava-demo/4.json");
        assert!(t.bad[0].why.starts_with("not JSON"), "{:?}", t.bad[0]);
        assert_eq!(t.dropped, 0);
        // No linked tab leads it: listed, with no tab.
        assert_eq!(read_teams(dir, &[], 0)[0].session_id, None);
    }

    #[test]
    fn a_task_without_an_id_is_dropped_and_odd_values_are_ignored() {
        assert_eq!(parse_task(&serde_json::json!({ "subject": "x", "status": "pending" })), None);
        let t = parse_task(&serde_json::json!({ "id": 12, "status": 3, "owner": ["x"], "blockedBy": "1", "subject": "  " })).unwrap();
        assert_eq!((t.id.as_str(), t.status, t.owner, t.blocked_by.len(), t.subject), ("12", TeamTaskStatus::Unknown, None, 0, None));
        let (members, lead) = parse_config(&serde_json::json!({ "members": "none", "leadSessionId": 5 }));
        assert_eq!((members.len(), lead.as_deref()), (0, Some("5")));
        let (members, _) = parse_config(&serde_json::json!({ "members": [{ "name": "team-lead" }, { "agentType": "x" }, { "name": "a" }] }));
        assert_eq!(members.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn a_team_is_led_by_its_conversation_or_its_session_name() {
        let links = [(2, "abcdef12-0000".to_owned()), (3, LEAD.to_owned())];
        assert_eq!(lead_of("x", Some(LEAD), &links), Some(3));
        assert_eq!(lead_of("session-abcdef12", None, &links), Some(2));
        assert_eq!(lead_of("session-abcdef13", Some("nobody"), &links), None);
    }

    /// Present-only and live-only: no `teams` folder, no thread and no watch; a tasks folder with
    /// no config is no team; a config gone (the session ended) ends the team.
    #[test]
    fn nothing_runs_without_the_folder_and_only_live_teams_are_listed() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().to_path_buf();
        std::fs::create_dir_all(claude.join("tasks").join("old-team")).unwrap();
        std::fs::write(claude.join("tasks").join("old-team").join("1.json"), r#"{"id":"1","status":"completed"}"#).unwrap();
        let d = claude.clone();
        let hub = TeamsHub::new(Arc::new(move || Some(d.clone())), Arc::new(Vec::new));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&b);
        assert_eq!(next(&b)["teams"], serde_json::json!(null), "no teams");
        assert!(!hub.running(), "a thread with no folder");
        assert_eq!((hub.watches(), hub.reads()), (0, 0));
        // The folder appears; the next watch looks again.
        std::fs::create_dir_all(claude.join("teams").join("old-team")).unwrap();
        hub.watch(&b);
        assert!(next(&b).get("teams").is_none(), "a teams folder with no config is no team");
        assert!(hub.running());
        assert!(live_teams(&claude).is_empty());
        hub.unwatch(&b);
        // A config that isn't JSON: the team listed, its file named, no members guessed.
        std::fs::write(claude.join("teams").join("old-team").join("config.json"), "{ not json").unwrap();
        let t = &read_teams(&claude, &[], 0)[0];
        assert_eq!((t.name.as_str(), t.members.len(), t.tasks.len()), ("old-team", 0, 1));
        assert_eq!(t.bad.iter().map(|b| b.file.as_str()).collect::<Vec<_>>(), ["teams/old-team/config.json"]);
    }

    /// A second watch is told what is known at once, and a read that found nothing new sends nothing.
    #[test]
    fn an_unchanged_read_sends_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        copy(Path::new(FIXTURE), &claude);
        let d = claude.clone();
        let hub = TeamsHub::new(Arc::new(move || Some(d.clone())), Arc::new(Vec::new));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&b);
        next(&b);
        let reads = hub.reads();
        hub.watch(&b);
        let until = Instant::now() + Duration::from_secs(5);
        while hub.reads() == reads && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(hub.reads(), reads + 1, "the watch read again");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(teams_of(&b).len(), 1, "only the known teams, at the watch: the read found nothing new");
        hub.unwatch(&b);
    }

    /// The watch: a task's change is seen and sent; nothing is read while nothing changes (no idle
    /// cost); a lock file's write wakes nothing; the config going ends the team; unwatched, every
    /// watch stops; and the files are never written.
    #[test]
    fn changes_are_seen_idle_costs_nothing_and_the_files_stay_as_they_were() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        copy(Path::new(FIXTURE), &claude);
        let snapshot = |p: &Path| -> Vec<(PathBuf, Vec<u8>)> {
            let mut out = Vec::new();
            for sub in ["teams/kaava-demo", "tasks/kaava-demo"] {
                for e in std::fs::read_dir(p.join(sub)).unwrap().flatten() {
                    if e.file_type().unwrap().is_file() {
                        out.push((e.path(), std::fs::read(e.path()).unwrap()));
                    }
                }
            }
            out.sort();
            out
        };
        let before = snapshot(&claude);
        let d = claude.clone();
        let hub = TeamsHub::new(Arc::new(move || Some(d.clone())), Arc::new(|| vec![(7, LEAD.to_owned())]));
        let b = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&b);
        let v = next(&b);
        assert_eq!((v["teams"][0]["name"].as_str(), v["teams"][0]["session_id"].as_u64()), (Some("kaava-demo"), Some(7)));
        assert_eq!(v["teams"][0]["tasks"].as_array().unwrap().len(), 4);
        assert_eq!(hub.watches(), 4, "teams, tasks, the team's folder and its tasks: each its own entries only");
        assert_eq!(snapshot(&claude), before, "nothing written");
        // Idle: nothing read.
        let reads = hub.reads();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(hub.reads(), reads, "a read while nothing changed");
        // A lock file is no task: no read.
        std::fs::write(claude.join("tasks").join("kaava-demo").join(".lock"), "").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(hub.reads(), reads, "a lock file woke a read");
        // A mailbox write (a folder under the team's): no read, the watches are non-recursive.
        std::fs::write(claude.join("teams").join("kaava-demo").join("inboxes").join("api-worker.json"), "[]").unwrap();
        std::fs::create_dir_all(claude.join("tasks").join("kaava-demo").join("sub")).unwrap();
        std::fs::write(claude.join("tasks").join("kaava-demo").join("sub").join("9.json"), "{}").unwrap();
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(hub.reads(), reads, "a write under a watched folder woke a read");
        // A task claimed: seen.
        std::fs::write(claude.join("tasks").join("kaava-demo").join("3.json"), r#"{"id":"3","subject":"Write the sync tests","status":"in_progress","owner":"researcher"}"#).unwrap();
        let v = next(&b);
        assert_eq!(v["teams"][0]["tasks"][2]["status"], "in_progress", "{v}");
        // The session ended: its config goes, and so does the team.
        std::fs::remove_file(claude.join("teams").join("kaava-demo").join("config.json")).unwrap();
        let v = next(&b);
        assert!(v.get("teams").is_none(), "{v}");
        hub.unwatch(&b);
        assert_eq!(hub.watches(), 0);
        let until = Instant::now() + Duration::from_secs(2);
        while hub.running() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!hub.running(), "the thread outlived its last watcher");
    }
}
