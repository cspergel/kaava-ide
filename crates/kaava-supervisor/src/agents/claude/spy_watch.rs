//! The Spy's watch (the Spy plan, Task 4): for each linked live Claude tab, its conversation's
//! files read as they change, read-only, and its [`SpyState`] sent to the connections that sent
//! `watch_spy`.
//!
//! - **What is read** ([`Reader`]): the conversation's transcript (found by its id, [`locate`]),
//!   and its own `<id>/subagents/` folder: `agent-<id>.meta.json` and `agent-<id>.jsonl` there,
//!   nothing else (a `.tmp` is Claude mid-write; another program's `agent-<hex>.jsonl` in the
//!   project folder is never a child, S11). Each file is read only when its size or write time
//!   changed, by a [`Tail`] or one shared open of the meta file.
//! - **When** ([`SpyWatch`]): one change notification ([`DirWatch`]) on the transcript's folder and
//!   everything under it (its `subagents/` included), its only handle on that folder: never one
//!   inside `<id>/`, which Claude moves on a worktree's exit (a watch there made the move fail). A
//!   notification marks the sessions of that folder due
//!   [`DEBOUNCE`] later, and no sooner than [`COALESCE`] after their last message: at most 4 a
//!   second per session, and none while nothing changes. No timer runs while nothing changes,
//!   but for a tab whose transcript is not there yet (no prompt yet, and no folder to watch),
//!   looked at every [`LOOK`], and a launched subagent whose folder is not there yet, looked at
//!   every [`DEBOUNCE`] for [`LOOK_FOR`].
//! - **Follows the link:** a new conversation (`/clear`, `/resume`) starts a new [`Spy`] on the new
//!   transcript; a transcript that moved (a worktree's exit) is found again by its id.
//! - **At the process's end:** one last read, every unfinished child `lost`, the watches stopped.
//!   The last state is kept for connections that watch later.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant, SystemTime},
};

use kaava_ipc::{ServerMsg, SessionId, SpyState, ToolNow};

use super::{
    clock, folder, locate,
    spy::{MetaRead, Spy, parse_meta},
    tail::{Tail, open_shared},
};
use crate::{backlog::Backlog, dir_watch::DirWatch};

/// From a notification to the read.
pub const DEBOUNCE: Duration = Duration::from_millis(100);
/// The least time between two messages of one session.
pub const COALESCE: Duration = Duration::from_millis(250);
/// How often a tab with no transcript to watch yet is looked at.
pub const LOOK: Duration = Duration::from_secs(2);
/// How long a launched subagent's missing folder is looked for.
pub const LOOK_FOR: Duration = Duration::from_secs(30);
/// A notification that never comes (a network path) is made up for this often.
const FALLBACK: Duration = Duration::from_secs(60);
/// A meta file larger than this is not one.
const META_MAX: u64 = 64 << 10;

/// One conversation's files, read as they change (see the module docs). No thread of its own.
#[derive(Debug)]
pub struct Reader {
    claude: PathBuf,
    conversation: String,
    cwd: Option<String>,
    lead: Option<Tail>,
    metas: HashMap<String, (u64, SystemTime)>,
    tails: HashMap<String, Tail>,
    pub spy: Spy,
    /// Meta files read (opens): with the tails' reads, a test's counter.
    meta_reads: u64,
    searched: bool,
    /// Files the lead's and the children's `Write`, `Edit`, `MultiEdit` and `NotebookEdit` calls
    /// named since the last [`Self::take_edits`]: the repo watcher's hint (repo safety §7, step 4).
    edits: Vec<String>,
}

/// The files `events`' edit calls name (their targets, a capped path's `…` dropped: its folder is
/// what counts), into `out`.
pub fn edited(events: &[super::tail::Event], out: &mut Vec<String>) {
    for e in events {
        if let super::tail::Event::ToolUse { name, target: Some(t), .. } = e
            && matches!(name.as_str(), "Write" | "Edit" | "MultiEdit" | "NotebookEdit")
        {
            out.push(t.trim_end_matches('…').to_owned());
        }
    }
}

impl Reader {
    /// Conversation `conversation` of a tab under Claude's folder `claude`, whose folder is `cwd`
    /// and whose process started at `process_start` (Unix ms).
    pub fn new(claude: &Path, conversation: &str, cwd: Option<String>, process_start: Option<u64>) -> Self {
        Self { claude: claude.to_path_buf(), conversation: conversation.to_owned(), cwd, lead: None, metas: HashMap::new(), tails: HashMap::new(), spy: Spy::new(process_start), meta_reads: 0, searched: false, edits: Vec::new() }
    }

    /// The files edit calls named since the last call (see the field).
    pub fn take_edits(&mut self) -> Vec<String> {
        std::mem::take(&mut self.edits)
    }

    pub fn conversation(&self) -> &str {
        &self.conversation
    }

    /// The folder Claude last said the tab is in.
    pub fn set_cwd(&mut self, cwd: Option<String>) {
        if cwd.is_some() && cwd != self.cwd {
            self.cwd = cwd;
            self.searched = false;
        }
    }

    /// Files opened so far (transcripts and meta files).
    pub fn reads(&self) -> u64 {
        self.meta_reads + self.lead.as_ref().map_or(0, |t| t.reads) + self.tails.values().map(|t| t.reads).sum::<u64>()
    }

    /// The transcript, once found.
    pub fn transcript(&self) -> Option<&Path> {
        self.lead.as_ref().map(Tail::path)
    }

    /// The folder to watch, with everything under it: the transcript's (or, before it is found, the
    /// one it will be in, if that exists). Never one inside the conversation's own `<id>/`: a handle
    /// there would stop Claude moving it (a worktree's exit, gate A5).
    pub fn folders(&self) -> Vec<(PathBuf, Watch)> {
        let project = match &self.lead {
            Some(t) => t.path().parent().map(Path::to_path_buf),
            None => self.cwd.as_deref().map(|c| self.claude.join("projects").join(folder::encode(c))),
        };
        match project {
            Some(p) if p.is_dir() => vec![(p, Watch::Tree)],
            // Not made yet (the first prompt in this folder makes it): `projects/` for new folders.
            _ if self.lead.is_none() && self.claude.join("projects").is_dir() => vec![(self.claude.join("projects"), Watch::NewFolders)],
            _ => Vec::new(),
        }
    }

    fn subagents(&self) -> Option<PathBuf> {
        Some(self.lead.as_ref()?.path().parent()?.join(&self.conversation).join("subagents"))
    }

    /// Whether the lead launched a child whose folder is not there yet.
    pub fn expects_folder(&self) -> bool {
        self.spy.expects_children() && self.subagents().is_none_or(|s| !s.is_dir())
    }

    /// Finds the transcript: where the tab's folder says first; the search of every project
    /// folder only once, or when it vanished from where it was (moved).
    fn locate(&mut self) {
        let fast = self.cwd.as_deref().map(|c| self.claude.join("projects").join(folder::encode(c)).join(format!("{}.jsonl", self.conversation)));
        let found = match fast.filter(|p| p.is_file()) {
            Some(p) => Some(p),
            None if !self.searched => {
                self.searched = true;
                locate::transcript(&self.claude, &self.conversation, self.cwd.as_deref())
            }
            None => None,
        };
        let Some(path) = found else { return };
        match &mut self.lead {
            Some(t) if t.path() != path => t.moved_to(path),
            Some(_) => {}
            None => self.lead = Some(Tail::new(path, &self.conversation)),
        }
    }

    /// Reads whatever changed (see the module docs).
    pub fn refresh(&mut self) {
        if self.lead.as_ref().is_none_or(|t| !t.exists()) {
            if self.lead.is_some() {
                self.searched = false; // moved: search by id
            }
            self.locate();
        }
        if let Some(t) = self.lead.as_mut()
            && t.changed()
            && let Ok(batch) = t.read()
        {
            if batch.restarted {
                self.spy.lead_restarted();
            }
            edited(&batch.events, &mut self.edits);
            self.spy.lead(&batch.events);
        }
        let Some(dir) = self.subagents() else { return };
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some((agent, kind)) = child_file(&name) else { continue };
            let Ok(m) = e.metadata() else { continue };
            let stamp = (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
            let at = m.modified().ok().map(clock::ms);
            match kind {
                ChildFile::Meta => {
                    if self.metas.get(&name) == Some(&stamp) {
                        continue;
                    }
                    self.metas.insert(name.clone(), stamp);
                    self.meta_reads += 1;
                    let read = if stamp.0 > META_MAX { MetaRead::Bad } else { read_meta(&e.path()) };
                    self.spy.meta(agent, read, at);
                }
                ChildFile::Transcript => {
                    let t = self.tails.entry(agent.to_owned()).or_insert_with(|| Tail::new(e.path(), &self.conversation));
                    if !t.changed() {
                        continue;
                    }
                    if let Ok(batch) = t.read() {
                        if batch.restarted {
                            self.spy.child_restarted(agent);
                        }
                        edited(&batch.events, &mut self.edits);
                        self.spy.child(agent, &batch.events, at);
                    }
                }
            }
        }
    }
}

fn read_meta(path: &Path) -> MetaRead {
    use std::io::Read;
    let mut bytes = Vec::new();
    match open_shared(path).and_then(|mut f| f.read_to_end(&mut bytes)) {
        Ok(_) => parse_meta(&bytes),
        Err(_) => MetaRead::Bad,
    }
}

/// How a folder is watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watch {
    /// The folder and everything under it, every change.
    Tree,
    /// Folders made in it only.
    NewFolders,
}

/// What a file in `subagents/` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildFile {
    Meta,
    Transcript,
}

/// A child's file in its session's `subagents/` folder: `agent-<id>.meta.json` or
/// `agent-<id>.jsonl`, `<id>` of letters, digits, `-` and `_`. Anything else (a `.tmp` Claude is
/// still writing, S12) is not.
pub fn child_file(name: &str) -> Option<(&str, ChildFile)> {
    let rest = name.strip_prefix("agent-")?;
    let (id, kind) = if let Some(id) = rest.strip_suffix(".meta.json") {
        (id, ChildFile::Meta)
    } else {
        (rest.strip_suffix(".jsonl")?, ChildFile::Transcript)
    };
    (!id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some((id, kind))
}

struct Tracked {
    reader: Reader,
    watches: Vec<((PathBuf, Watch), DirWatch)>,
    /// A notification came: read then.
    due: Option<Instant>,
    /// Looked at then with no notification (nothing to watch yet, or a subagent's folder awaited).
    poll_at: Option<Instant>,
    last_sent: Option<Instant>,
    sent: Option<SpyState>,
    /// The process ended (Unix ms): one last read, then it is dropped.
    ending: Option<u64>,
    /// A launched subagent's folder is looked for until then.
    look_until: Option<Instant>,
}

impl Tracked {
    fn new(reader: Reader) -> Self {
        Self { reader, watches: Vec::new(), due: Some(Instant::now()), poll_at: None, last_sent: None, sent: None, ending: None, look_until: None }
    }

    fn next(&self) -> Option<Instant> {
        [self.due, self.poll_at].into_iter().flatten().min()
    }
}

#[derive(Default)]
struct State {
    tracked: HashMap<SessionId, Tracked>,
    started: bool,
    stop: bool,
    /// Files read by readers already dropped (a test's counter).
    reads_done: u64,
}

/// Told each session's new state (outside the watch's lock).
pub type Report = Box<dyn Fn(SessionId, SpyState) + Send + Sync>;

/// Told each file an edit call named (outside the watch's lock): the repo watcher's `touched`.
pub type EditHook = Arc<dyn Fn(&str) + Send + Sync>;

/// The thread that reads linked sessions' files as they change (see the module docs).
pub struct SpyWatch {
    state: Mutex<State>,
    wake: Condvar,
    report: Report,
    on_edit: Mutex<Option<EditHook>>,
}

impl SpyWatch {
    pub fn new(report: Report) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), wake: Condvar::new(), report, on_edit: Mutex::default() })
    }

    /// From now on, `hook` is told each file the sessions' edit calls name.
    pub fn on_edit(&self, hook: EditHook) {
        *self.on_edit.lock().unwrap() = Some(hook);
    }

    /// Spies on tab `id`'s conversation `conversation` from now on (a new conversation replaces
    /// the one it had: `/clear` starts with no children, S7).
    pub fn follow(self: &Arc<Self>, id: SessionId, claude: &Path, conversation: &str, cwd: Option<String>, process_start: Option<u64>) {
        let mut st = self.state.lock().unwrap();
        let mut old = None;
        match st.tracked.get_mut(&id) {
            Some(t) if t.reader.conversation() == conversation => {
                t.reader.set_cwd(cwd);
                t.due.get_or_insert_with(Instant::now);
            }
            _ => {
                old = st.tracked.insert(id, Tracked::new(Reader::new(claude, conversation, cwd, process_start)));
                if let Some(o) = &old {
                    st.reads_done += o.reader.reads();
                }
            }
        }
        if !st.started {
            st.started = true;
            let me = Arc::clone(self);
            if std::thread::Builder::new().name("claude-spy".into()).spawn(move || me.run()).is_err() {
                st.started = false;
            }
        }
        drop(st);
        drop(old); // its watches, outside the lock (a watch's thread takes it to notify)
        self.wake.notify_one();
    }

    /// What tab `id`'s pid file says it waits for, or nothing.
    pub fn waiting(&self, id: SessionId, what: Option<String>) {
        let mut st = self.state.lock().unwrap();
        if let Some(t) = st.tracked.get_mut(&id)
            && t.reader.spy.waiting(what)
        {
            mark(t, Instant::now());
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Tab `id`'s process ended at `at` (Unix ms).
    pub fn ended(&self, id: SessionId, at: u64) {
        let mut st = self.state.lock().unwrap();
        if let Some(t) = st.tracked.get_mut(&id) {
            t.ending = Some(at);
            t.due = Some(Instant::now());
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Child `child`'s last tool calls in tab `id`'s conversation.
    pub fn detail(&self, id: SessionId, child: &str) -> Option<Vec<ToolNow>> {
        self.state.lock().unwrap().tracked.get(&id).and_then(|t| t.reader.spy.detail(child))
    }

    /// Files read so far, by every reader.
    pub fn reads(&self) -> u64 {
        let st = self.state.lock().unwrap();
        st.reads_done + st.tracked.values().map(|t| t.reader.reads()).sum::<u64>()
    }

    /// Change notifications armed now (a test's view: none once every tab has ended).
    pub fn watches(&self) -> usize {
        self.state.lock().unwrap().tracked.values().map(|t| t.watches.len()).sum()
    }

    pub fn stop(&self) {
        let mut st = self.state.lock().unwrap();
        st.stop = true;
        let watches: Vec<_> = st.tracked.values_mut().flat_map(|t| std::mem::take(&mut t.watches)).collect();
        drop(st);
        drop(watches);
        self.wake.notify_one();
    }

    fn run(self: Arc<Self>) {
        let me = Arc::downgrade(&self);
        let mut st = self.state.lock().unwrap();
        loop {
            if st.stop {
                return;
            }
            let now = Instant::now();
            let mut out = Vec::new();
            let mut gone = Vec::new();
            let mut dropped: Vec<((PathBuf, Watch), DirWatch)> = Vec::new();
            let mut edits = Vec::new();
            for (&id, t) in st.tracked.iter_mut() {
                if !t.next().is_some_and(|d| d <= now) {
                    continue;
                }
                t.due = None;
                t.poll_at = None;
                t.reader.refresh();
                edits.extend(t.reader.take_edits());
                if let Some(at) = t.ending {
                    t.reader.spy.ended(at);
                    gone.push(id);
                }
                dropped.extend(rewatch(&me, id, t));
                // Looked at again with no notification: a subagent's folder awaited (for
                // LOOK_FOR at most), or a tab with nothing to watch yet.
                if t.ending.is_none() && t.watches.is_empty() && t.reader.expects_folder() {
                    let until = *t.look_until.get_or_insert(now + LOOK_FOR);
                    t.poll_at = (now < until).then_some(now + DEBOUNCE);
                } else {
                    t.look_until = None;
                }
                if t.ending.is_none() && t.watches.is_empty() && t.poll_at.is_none() {
                    t.poll_at = Some(now + LOOK);
                }
                let state = t.reader.spy.state();
                if t.sent.as_ref() != Some(&state) {
                    t.sent = Some(state.clone());
                    t.last_sent = Some(now);
                    out.push((id, state));
                }
            }
            let mut ended = Vec::new();
            for id in gone {
                if let Some(t) = st.tracked.remove(&id) {
                    st.reads_done += t.reader.reads();
                    ended.push(t);
                }
            }
            if !out.is_empty() || !dropped.is_empty() || !ended.is_empty() || !edits.is_empty() {
                drop(st);
                // Watches are dropped outside the lock: a watch's thread takes it to notify.
                drop(dropped);
                drop(ended);
                for (id, s) in out {
                    (self.report)(id, s);
                }
                let hook = self.on_edit.lock().unwrap().clone();
                if let Some(hook) = hook {
                    for path in &edits {
                        hook(path);
                    }
                }
                st = self.state.lock().unwrap();
                continue;
            }
            let now = Instant::now();
            let next = st.tracked.values().filter_map(Tracked::next).min();
            if next.is_some_and(|n| n <= now) {
                continue;
            }
            st = match next {
                Some(at) => self.wake.wait_timeout(st, at.saturating_duration_since(now)).unwrap().0,
                None => self.wake.wait(st).unwrap(),
            };
        }
    }
}

/// A notification (or a fact) for `t`: read [`DEBOUNCE`] from now, and no sooner than
/// [`COALESCE`] after its last message.
fn mark(t: &mut Tracked, now: Instant) {
    if t.due.is_none() {
        let mut at = now + DEBOUNCE;
        if let Some(last) = t.last_sent {
            at = at.max(last + COALESCE);
        }
        t.due = Some(at);
    }
}

/// The watches `t` needs now: its folders' (added as they appear), none once it is ending. The
/// ones it no longer needs are returned, to be dropped outside the lock.
fn rewatch(me: &Weak<SpyWatch>, id: SessionId, t: &mut Tracked) -> Vec<((PathBuf, Watch), DirWatch)> {
    let want = if t.ending.is_some() { Vec::new() } else { t.reader.folders() };
    let (keep, stale): (Vec<_>, Vec<_>) = std::mem::take(&mut t.watches).into_iter().partition(|(p, _)| want.contains(p));
    t.watches = keep;
    for (dir, how) in want {
        if t.watches.iter().any(|((p, h), _)| *p == dir && *h == how) {
            continue;
        }
        let me = me.clone();
        let wake = move || notify(&me, id);
        let w = match how {
            Watch::Tree => DirWatch::start_tree(&dir, FALLBACK, FALLBACK, wake),
            Watch::NewFolders => DirWatch::start_folders(&dir, FALLBACK, FALLBACK, wake),
        };
        if let Ok(w) = w {
            t.watches.push(((dir, how), w));
        }
    }
    stale
}

fn notify(me: &Weak<SpyWatch>, id: SessionId) {
    if let Some(w) = me.upgrade() {
        let mut st = w.state.lock().unwrap();
        if let Some(t) = st.tracked.get_mut(&id) {
            mark(t, Instant::now());
        }
        drop(st);
        w.wake.notify_one();
    }
}
/// FILETIME ticks (100 ns since 1601) in Unix milliseconds.
pub fn filetime_ms(ticks: u64) -> Option<u64> {
    ticks.checked_sub(116_444_736_000_000_000).map(|t| t / 10_000)
}

/// The Spy's side of the supervisor: the watch, each tab's last state, and the connections that
/// watch them.
pub struct SpyHub {
    watch: Arc<SpyWatch>,
    last: Mutex<HashMap<SessionId, SpyState>>,
    listeners: Mutex<Vec<Arc<Backlog>>>,
    /// Each Claude tab's Claude folder and process start (Unix ms), from its spawn.
    tabs: Mutex<HashMap<SessionId, (PathBuf, Option<u64>)>>,
}

impl SpyHub {
    pub fn new() -> Arc<Self> {
        Arc::new_cyclic(|me: &Weak<SpyHub>| {
            let hub = me.clone();
            let watch = SpyWatch::new(Box::new(move |id, state| {
                if let Some(h) = hub.upgrade() {
                    h.publish(id, state);
                }
            }));
            SpyHub { watch, last: Mutex::default(), listeners: Mutex::default(), tabs: Mutex::default() }
        })
    }

    /// Claude tab `id` started: its Claude folder, and its process's creation time (FILETIME ticks).
    pub fn claude_tab(&self, id: SessionId, claude: &Path, proc_start: u64) {
        self.tabs.lock().unwrap().insert(id, (claude.to_path_buf(), filetime_ms(proc_start)));
    }

    /// Tab `id`'s link: conversation `conversation`, in `cwd`.
    pub fn linked(&self, id: SessionId, conversation: &str, cwd: Option<String>) {
        let Some((claude, start)) = self.tabs.lock().unwrap().get(&id).cloned() else { return };
        self.watch.follow(id, &claude, conversation, cwd, start);
    }

    pub fn waiting(&self, id: SessionId, what: Option<String>) {
        self.watch.waiting(id, what);
    }

    /// From now on, `hook` is told each file the sessions' edit calls name (the repo watcher's
    /// `touched`, wired by the server).
    pub fn on_edit(&self, hook: EditHook) {
        self.watch.on_edit(hook);
    }

    /// Tab `id`'s process ended.
    pub fn ended(&self, id: SessionId) {
        if self.tabs.lock().unwrap().remove(&id).is_some() {
            self.watch.ended(id, clock::now_ms());
        }
    }

    fn publish(&self, id: SessionId, state: SpyState) {
        self.last.lock().unwrap().insert(id, state.clone());
        let mut listeners = self.listeners.lock().unwrap();
        listeners.retain(|b| !b.is_finished());
        for b in listeners.iter() {
            b.send(ServerMsg::Spy { session_id: id, spy: Box::new(state.clone()) });
        }
    }

    /// Every state from now on goes to `backlog`, after every one known now.
    pub fn listen(&self, backlog: &Arc<Backlog>) {
        let last = self.last.lock().unwrap();
        let mut listeners = self.listeners.lock().unwrap();
        let mut known: Vec<_> = last.iter().collect();
        known.sort_by_key(|(id, _)| **id);
        for (id, s) in known {
            backlog.send(ServerMsg::Spy { session_id: *id, spy: Box::new(s.clone()) });
        }
        listeners.push(Arc::clone(backlog));
    }

    /// Tab `id` is gone (closed): its last state is forgotten.
    pub fn removed(&self, id: SessionId) {
        self.last.lock().unwrap().remove(&id);
    }

    /// The answer to `spy_detail`.
    pub fn detail(&self, id: SessionId, child: &str) -> ServerMsg {
        ServerMsg::SpyDetail { session_id: id, child: child.to_owned(), tools: self.watch.detail(id, child).unwrap_or_default() }
    }

    pub fn reads(&self) -> u64 {
        self.watch.reads()
    }

    pub fn watches(&self) -> usize {
        self.watch.watches()
    }

    pub fn stop(&self) {
        self.watch.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_childs_own_files_count() {
        assert_eq!(child_file("agent-a8f8f27e2f359095d.meta.json"), Some(("a8f8f27e2f359095d", ChildFile::Meta)));
        assert_eq!(child_file("agent-a8f8f27e2f359095d.jsonl"), Some(("a8f8f27e2f359095d", ChildFile::Transcript)));
        for no in ["agent-a1.meta.json.tmp", "agent-.jsonl", "agent-a1.json", "a1.jsonl", "agent-a/b.jsonl", "agent-..\\x.jsonl", "agent-a1.jsonl.tmp"] {
            assert_eq!(child_file(no), None, "{no}");
        }
    }

    /// The repo watcher's hint: the files the edit calls name (a capped path's `…` dropped), and
    /// no other tool's.
    #[test]
    fn edit_calls_name_their_files() {
        let line = |id: &str, name: &str, key: &str, value: &str| {
            format!(r#"{{"type":"assistant","sessionId":"c","message":{{"content":[{{"type":"tool_use","id":"{id}","name":"{name}","input":{{"{key}":"{value}"}}}}]}}}}"#)
        };
        let long = format!("C:\\\\work\\\\App\\\\src\\\\{}.rs", "x".repeat(120));
        let text = [
            line("t1", "Write", "file_path", "C:\\\\work\\\\App\\\\src\\\\a.rs"),
            line("t2", "Edit", "file_path", "C:\\\\work\\\\App\\\\b.rs"),
            line("t3", "Read", "file_path", "C:\\\\work\\\\App\\\\c.rs"),
            line("t4", "Bash", "command", "cargo test"),
            line("t5", "MultiEdit", "file_path", &long),
            line("t6", "NotebookEdit", "notebook_path", "C:\\\\work\\\\App\\\\n.ipynb"),
        ]
        .join("\n")
            + "\n";
        let events = super::super::tail::events(text.as_bytes(), "c");
        let mut out = Vec::new();
        edited(&events, &mut out);
        assert_eq!(&out[..2], [r"C:\work\App\src\a.rs", r"C:\work\App\b.rs"]);
        assert!(out[2].starts_with(r"C:\work\App\src\x") && !out[2].ends_with('…'), "{}", out[2]);
        assert_eq!(out[3], r"C:\work\App\n.ipynb");
        assert_eq!(out.len(), 4, "{out:?}");
    }

    #[test]
    fn a_filetime_is_unix_ms() {
        assert_eq!(filetime_ms(116_444_736_000_000_000), Some(0));
        assert_eq!(filetime_ms(134_400_535_615_276_130), Some(1_795_579_961_527));
        assert_eq!(filetime_ms(1), None);
    }

    #[test]
    fn a_notification_is_read_after_the_debounce_and_after_the_coalescing() {
        let mut t = Tracked::new(Reader::new(Path::new("C:\\none"), "c", None, None));
        t.due = None;
        let now = Instant::now();
        mark(&mut t, now);
        assert_eq!(t.due, Some(now + DEBOUNCE));
        mark(&mut t, now + Duration::from_millis(50));
        assert_eq!(t.due, Some(now + DEBOUNCE), "a second notification does not push it back");
        t.due = None;
        t.last_sent = Some(now);
        mark(&mut t, now + Duration::from_millis(10));
        assert_eq!(t.due, Some(now + COALESCE), "no sooner than 250 ms after the last message");
    }
}
