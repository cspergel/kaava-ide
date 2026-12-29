//! The Spy's watch (the Spy plan, Task 4): for each linked live Claude tab, its conversation's
//! files read as they change, read-only, and its [`SpyState`] sent to the connections that sent
//! `watch_spy`.
//!
//! - **What is read** ([`Reader`]): the conversation's transcript (found by its id, [`locate`]),
//!   and its own `<id>/subagents/` folder: `agent-<id>.meta.json` and `agent-<id>.jsonl` there,
//!   nothing else (a `.tmp` is Claude mid-write; another program's `agent-<hex>.jsonl` in the
//!   project folder is never a child, S11). Each file is read only when its size or write time
//!   changed, by a [`Tail`] or one shared open of the meta file.
//! - **When** ([`SpyWatch`]): one watch per project folder, shared by every session in it
//!   (`ReadDirectoryChangesW`, `repo::fs_watch`: it names what changed), its only handle on that
//!   folder: never one inside `<id>/`, which Claude moves on a worktree's exit. Its filter
//!   ([`classify`]) keeps only the tracked conversations' own files and drops the rest (the
//!   plugin's transcripts, `tool-results/`, a `.tmp`) before anything wakes; it tells each session
//!   what changed ([`hint`]), and the read takes only that part: a child's own transcript named
//!   is that child's read alone, never a listing and a stat of every child (SM1). A read comes [`DEBOUNCE`] after a
//!   change, and no sooner than [`COALESCE`] after the last one, or [`MINOR_EVERY`] when only a
//!   child's transcript changed.
//! - **Messages:** a state change ([`significant`]: a child come or gone, its state, the folded
//!   counts, the plan, what the session waits for) is sent at once, no sooner than [`COALESCE`]
//!   after the last message; counts and calls at most once every [`MINOR_EVERY`] (2 s, the user's decision of 2026-11-27); nothing while
//!   nothing changes (gate A1 measured the older 4-a-second rate as the cost). No timer runs while
//!   nothing changes, but for a tab whose project folder is not there yet (watched through
//!   `projects/` for new folders) or that has nothing to watch (looked at every [`LOOK`]).
//! - **Follows the link:** a new conversation (`/clear`, `/resume`) starts a new [`Spy`] on the new
//!   transcript; a transcript that moved (a worktree's exit) is found again by its id.
//! - **At the process's end:** one last read, every unfinished child `lost`, the watches stopped.
//!   The last state is kept for connections that watch later.
//! - **The files its agents write** ([`Touched`]), lead and children, go to the collision radar
//!   ([`SpyWatch::on_touch`]): no read of its own, the same records. How far each session is read
//!   ([`SpyWatch::read_through`]: behind from a notice until the read after it is handed over to
//!   the hooks) and each pass that hands reads over ([`SpyWatch::on_read`]) let the radar judge a
//!   disk change only once the edit call that may explain it is in.
//! - **Their usage** (the quota forecaster's), lead and children, goes to the usage reader
//!   ([`SpyWatch::on_usage`]): the same reads, the usage-only parse of the tail.
//! - **Their build and test runs** (the Spy plan, Task 11), lead and children, go to the checks'
//!   book ([`SpyWatch::on_checks`]): the same reads, counts and states only.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, Weak},
    time::{Duration, Instant, SystemTime},
};

use kaava_ipc::{ServerMsg, SessionId, SpyState, ToolNow};

use super::{
    clock, folder, locate,
    spy::{MetaRead, Spy, parse_meta},
    tail::{Look, Tail, open_shared},
};
use crate::{
    backlog::Backlog,
    dir_watch::DirWatch,
    repo::fs_watch::{FsWatcher, GONE, OVERFLOW, WatchId},
};

/// From a notification to the read.
pub const DEBOUNCE: Duration = Duration::from_millis(100);
/// The least time between two messages (or reads) of one session when its state changed.
pub const COALESCE: Duration = Duration::from_millis(250);
/// The least time between two messages (or reads) of one session when only counts and calls changed
/// (a child's or the lead's call, a tool count): the A1 gate's load measured them as the cost.
pub const MINOR_EVERY: Duration = Duration::from_secs(2);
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
    /// The tab's own worktree (an isolated session's), when it is another folder than `cwd`: its
    /// transcript is in that folder's project folder while it runs (E2E run 2: receipts "not seen").
    own: Option<String>,
    /// The project folders the transcript may be in ([`Self::candidates`]), made again only when
    /// `cwd` or `own` changes (A1: not at each read).
    cands: Vec<PathBuf>,
    lead: Option<Tail>,
    metas: HashMap<String, (u64, SystemTime)>,
    tails: HashMap<String, Tail>,
    pub spy: Spy,
    /// Meta files read (opens): with the tails' reads, a test's counter.
    meta_reads: u64,
    searched: bool,
    /// The lead's transcript was there at its last stat: so is its folder (no `is_dir` of it at each
    /// read). A folder gone since is the shared watch's `GONE`, which reads the lead again.
    lead_seen: bool,
    /// Stats of the lead's transcript and of its folder (a test's counter: each a file open on
    /// Windows).
    stats: std::cell::Cell<u64>,
    /// Looks at the children's files: listings of `subagents/` and stats of a child's transcript
    /// (a test's counter: SM1, their cost is to grow with the children that changed only).
    child_looks: u64,
    /// Files the lead's and the children's `Write`, `Edit`, `MultiEdit` and `NotebookEdit` calls
    /// named since the last [`Self::take_edits`]: the repo watcher's hint (repo safety §7, step 4).
    edits: Vec<String>,
    /// What the radar is told, since the last [`Self::take_touches`].
    touches: Vec<Touched>,
    /// Edit calls with no result yet (their results are the radar's), oldest first.
    open_edits: std::collections::VecDeque<String>,
    /// The usage records read since the last [`Self::take_usage`], per file read.
    usage: Vec<crate::usage::reader::SpyUsage>,
    /// The lead's prompts since the last [`Self::take_prompts`]: the composer's receipts (M1.2).
    prompts: Vec<super::tail::Prompt>,
    /// The build and test runs the lead and the children started or ended since the last
    /// [`Self::take_runs`], each with a folder (the record's, else the tab's).
    runs: Vec<crate::checks::Run>,
}

/// The most edit calls awaiting a result a reader keeps (a result never written can't grow it).
const OPEN_EDITS: usize = 64;

/// What the collision radar is told of a conversation's written files (the radar plan, §2.1), in
/// the order its records gave them. `child`: the subagent whose own transcript said it (`None`:
/// the lead's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touched {
    /// An edit call (`id`) or a `file-history-delta` (no id) named `path`: absolute, or relative to
    /// `cwd` (the record's, else the tab's).
    Edit { child: Option<String>, id: Option<String>, path: String, cwd: Option<String>, at: Option<u64> },
    /// Edit call `id`'s result came at `at`: the file is written by then (`failed`: the call was an
    /// error, and wrote nothing).
    Done { child: Option<String>, id: String, at: Option<u64>, failed: bool },
    /// That transcript was read again from its start: what it said before is forgotten (it comes
    /// again).
    Restarted { child: Option<String> },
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
        let mut r = Self {
            claude: claude.to_path_buf(),
            conversation: conversation.to_owned(),
            cwd,
            own: None,
            cands: Vec::new(),
            lead: None,
            metas: HashMap::new(),
            tails: HashMap::new(),
            spy: Spy::new(process_start),
            meta_reads: 0,
            searched: false,
            lead_seen: false,
            stats: std::cell::Cell::new(0),
            child_looks: 0,
            edits: Vec::new(),
            touches: Vec::new(),
            open_edits: std::collections::VecDeque::new(),
            usage: Vec::new(),
            prompts: Vec::new(),
            runs: Vec::new(),
        };
        r.cands = r.find_candidates();
        r
    }

    /// The build and test runs read since the last call (see the field).
    pub fn take_runs(&mut self) -> Vec<crate::checks::Run> {
        std::mem::take(&mut self.runs)
    }

    fn ran(&mut self, runs: Vec<crate::checks::Run>) {
        for mut r in runs {
            if r.cwd.is_none() {
                r.cwd.clone_from(&self.cwd);
            }
            self.runs.push(r);
        }
    }

    /// The prompts the lead's transcript recorded since the last call (a child's are its lead's
    /// words to it, never the user's: not here).
    pub fn take_prompts(&mut self) -> Vec<super::tail::Prompt> {
        std::mem::take(&mut self.prompts)
    }

    /// The files edit calls named since the last call (see the field).
    pub fn take_edits(&mut self) -> Vec<String> {
        std::mem::take(&mut self.edits)
    }

    /// What the radar is to be told since the last call (see [`Touched`]).
    pub fn take_touches(&mut self) -> Vec<Touched> {
        std::mem::take(&mut self.touches)
    }

    /// The usage records read since the last call, per file read (the usage reader's).
    pub fn take_usage(&mut self) -> Vec<crate::usage::reader::SpyUsage> {
        std::mem::take(&mut self.usage)
    }

    /// What `batch`, read from `tail`, holds for the usage reader: its records and the bytes its
    /// lines span (sent even with no record, so the reader's offset follows).
    fn usage_of(usage: &mut Vec<crate::usage::reader::SpyUsage>, tail: &Tail, batch: &mut super::tail::Batch) {
        if batch.usage_span.is_some() || !batch.usage.is_empty() {
            usage.push(crate::usage::reader::SpyUsage { path: tail.path().to_path_buf(), identity: tail.identity(), span: batch.usage_span, restarted: batch.restarted, records: std::mem::take(&mut batch.usage) });
        }
    }

    /// The touches in `batch`, read from the lead's (`child` `None`) or a child's transcript.
    fn touched(&mut self, child: Option<&str>, batch: &super::tail::Batch) {
        let child = child.map(str::to_owned);
        if batch.restarted {
            self.touches.push(Touched::Restarted { child: child.clone() });
        }
        for e in &batch.edits {
            if let Some(id) = &e.id {
                self.open_edits.push_back(id.clone());
                if self.open_edits.len() > OPEN_EDITS {
                    self.open_edits.pop_front();
                }
            }
            self.touches.push(Touched::Edit { child: child.clone(), id: e.id.clone(), path: e.path.clone(), cwd: e.cwd.clone().or_else(|| self.cwd.clone()), at: e.at });
        }
        for ev in &batch.events {
            if let super::tail::Event::ToolResult { id, is_error, at, .. } = ev
                && let Some(i) = self.open_edits.iter().position(|o| o == id)
            {
                self.open_edits.remove(i);
                self.touches.push(Touched::Done { child: child.clone(), id: id.clone(), at: *at, failed: *is_error });
            }
        }
    }

    pub fn conversation(&self) -> &str {
        &self.conversation
    }

    /// The folder Claude last said the tab is in.
    pub fn set_cwd(&mut self, cwd: Option<String>) {
        if cwd.is_some() && cwd != self.cwd {
            self.cwd = cwd;
            self.searched = false;
            self.cands = self.find_candidates();
        }
    }

    /// The tab's own worktree (see the field): its project folder is looked in and watched too.
    pub fn set_own(&mut self, own: Option<String>) {
        if own.is_some() && own != self.own {
            self.own = own;
            self.searched = false;
            self.cands = self.find_candidates();
        }
    }

    /// The project folders the transcript may be in, before it is found: the tab's folder's, then
    /// its own worktree's (each once).
    fn candidates(&self) -> &[PathBuf] {
        &self.cands
    }

    fn find_candidates(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for c in [self.cwd.as_deref(), self.own.as_deref()].into_iter().flatten() {
            let p = self.claude.join("projects").join(folder::encode(c));
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// Whether the lead's transcript is there and changed since its last read (one open, kept for
    /// the read; none before it is found).
    fn look_lead(&mut self) -> Option<Look> {
        let t = self.lead.as_mut()?;
        self.stats.set(self.stats.get() + 1);
        Some(t.look())
    }

    /// Files opened so far for the lead's transcript, its looks included (a test's counter).
    pub fn lead_opens(&self) -> u64 {
        self.lead.as_ref().map_or(0, |t| t.opens)
    }

    /// Files opened so far for the children's transcripts, their looks included (a test's counter).
    pub fn child_opens(&self) -> u64 {
        self.tails.values().map(|t| t.opens).sum()
    }

    /// Stats of the lead's transcript and of its folder so far (see the field).
    pub fn stats(&self) -> u64 {
        self.stats.get()
    }

    /// Listings of `subagents/` and stats of the children's transcripts so far (see the field).
    pub fn child_looks(&self) -> u64 {
        self.child_looks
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
        // Not found yet, with a worktree of its own: each candidate folder that is there, and
        // `projects/` for one not made yet (E2E run 2: the transcript was under the worktree's).
        if self.lead.is_none() && self.own.is_some() {
            let mut out = Vec::new();
            let mut missing = false;
            for p in self.candidates() {
                self.stats.set(self.stats.get() + 1);
                if p.is_dir() {
                    out.push((p.clone(), Watch::Tree));
                } else {
                    missing = true;
                }
            }
            if missing && self.claude.join("projects").is_dir() {
                out.push((self.claude.join("projects"), Watch::NewFolders));
            }
            return out;
        }
        let project = match &self.lead {
            Some(t) => self.watch_set(t.path()).folder,
            None => self.cwd.as_deref().map(|c| self.claude.join("projects").join(folder::encode(c))),
        };
        // The transcript's own folder holds it: seen at its last stat, it is there (see `lead_seen`).
        let there = |p: &Path| {
            if self.lead.is_some() && self.lead_seen {
                return true;
            }
            self.stats.set(self.stats.get() + 1);
            p.is_dir()
        };
        // Found outside the tab's own folders (a Resume in a worktree found its transcript where
        // Claude moved it on exit: E2E run 3): those folders are watched too, for its new lines there.
        let away: Vec<PathBuf> = match (&self.lead, &project) {
            (Some(_), Some(p)) => self.candidates().iter().filter(|c| *c != p).cloned().collect(),
            _ => Vec::new(),
        };
        if !away.is_empty() {
            let mut out: Vec<(PathBuf, Watch)> = project.into_iter().map(|p| (p, Watch::Tree)).collect();
            let mut missing = false;
            for c in away {
                self.stats.set(self.stats.get() + 1);
                if c.is_dir() {
                    out.push((c, Watch::Tree));
                } else {
                    missing = true;
                }
            }
            if missing && self.claude.join("projects").is_dir() {
                out.push((self.claude.join("projects"), Watch::NewFolders));
            }
            return out;
        }
        match project {
            Some(p) if there(&p) => vec![(p, Watch::Tree)],
            // Not made yet (the first prompt in this folder makes it): `projects/` for new folders.
            _ if self.lead.is_none() && self.claude.join("projects").is_dir() => vec![(self.claude.join("projects"), Watch::NewFolders)],
            _ => Vec::new(),
        }
    }

    /// What Claude's adapter says the Spy may read of the found transcript `transcript`
    /// (`Adapter::watch_set`, the adapters plan, Task A3).
    fn watch_set(&self, transcript: &Path) -> crate::agents::WatchSet {
        use crate::agents::Adapter;
        super::adapter::CLAUDE.watch_set(&self.claude, &self.conversation, transcript)
    }

    fn subagents(&self) -> Option<PathBuf> {
        self.watch_set(self.lead.as_ref()?.path()).children
    }

    /// Whether the lead launched a child whose folder is not there yet.
    pub fn expects_folder(&self) -> bool {
        self.spy.expects_children() && self.subagents().is_none_or(|s| !s.is_dir())
    }

    /// Finds the transcript: where the tab's folder says first; the search of every project
    /// folder only once, or when it vanished from where it was (moved).
    fn locate(&mut self) {
        // Where the tab's folder says, then its own worktree's (a stat each: no search).
        let name = format!("{}.jsonl", self.conversation);
        let fast = self.candidates().iter().map(|d| d.join(&name)).find(|p| p.is_file());
        let found = match fast {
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
        self.refresh_parts(true, true);
    }

    /// Reads what changed of the lead's transcript (`lead`) and of the subagents' folder (`subs`).
    pub fn refresh_parts(&mut self, lead: bool, subs: bool) {
        if lead {
            self.refresh_lead();
        }
        if subs {
            self.refresh_subs();
        }
    }

    /// Reads what the watch's notices named ([`hint`] bits `h`; `named`: the children whose own
    /// transcripts they named). SM1: a child's notice reads that child only (no listing of the
    /// folder, no stat of the others); a meta file's lists the folder and reads its metas, new
    /// children and the named ones; only [`hint::EVERY`] (a first read, an overflow, a look with no
    /// notice), or a child's notice with no name, looks at every child.
    pub fn refresh_hinted(&mut self, h: u32, named: &HashSet<String>) {
        if h & hint::LEAD != 0 {
            self.refresh_lead();
        }
        let child = h & hint::CHILD != 0;
        if h & hint::EVERY != 0 || (child && named.is_empty()) {
            self.refresh_subs_in(None, true);
        } else if h & hint::META != 0 {
            self.refresh_subs_in(Some(named), true);
        } else if child {
            self.refresh_subs_in(Some(named), false);
        }
    }

    /// A lead found outside the tab's own folders (where Claude moved it on an exit) goes on in the
    /// tab's folder once Claude writes it there (E2E run 3: a Resume in the lead's worktree, and the
    /// build prompt's receipt "not seen" for 20 s): followed there, a stat per candidate, only then.
    fn follow_candidate(&mut self) {
        let Some(lead) = self.lead.as_mut() else { return };
        if lead.path().parent().is_some_and(|d| self.cands.iter().any(|c| c == d)) {
            return;
        }
        let name = format!("{}.jsonl", self.conversation);
        for d in &self.cands {
            self.stats.set(self.stats.get() + 1);
            let p = d.join(&name);
            if p.is_file() {
                lead.moved_to(p);
                return;
            }
        }
    }

    fn refresh_lead(&mut self) {
        self.follow_candidate();
        // One open says both whether it is there and whether it changed, and is the read's when it
        // did (A1: a stat is a file open on Windows too, per read of every working tab).
        let there = |l: &Option<Look>| matches!(l, Some(Look::Same | Look::Changed(_)));
        let mut look = self.look_lead();
        if !there(&look) {
            if self.lead.is_some() {
                self.searched = false; // moved: search by id
            }
            self.locate();
            look = self.look_lead();
        }
        self.lead_seen = there(&look);
        if let Some(Look::Changed(opened)) = look
            && let Some(t) = self.lead.as_mut()
            && let Ok(mut batch) = t.read_looked(opened)
        {
            Self::usage_of(&mut self.usage, t, &mut batch);
            if batch.restarted {
                self.spy.lead_restarted();
            }
            edited(&batch.events, &mut self.edits);
            self.ran(std::mem::take(&mut batch.checks));
            self.spy.lead(&batch.events);
            self.spy.lead_mode(batch.permission_mode.as_deref());
            self.spy.lead_model(batch.model.take());
            self.touched(None, &batch);
            self.prompts.extend_from_slice(&batch.prompts);
        }
    }

    fn refresh_subs(&mut self) {
        self.refresh_subs_in(None, true);
    }

    /// The subagents' folder: listed (`list`: its meta files read when changed, and each child's
    /// transcript looked at, or with `named` only the named ones and those not seen before), or
    /// only the `named` children's transcripts looked at (no listing).
    fn refresh_subs_in(&mut self, named: Option<&HashSet<String>>, list: bool) {
        let Some(dir) = self.subagents() else { return };
        if !list {
            for agent in named.into_iter().flatten() {
                let path = dir.join(format!("agent-{agent}.jsonl"));
                self.read_child(agent, path);
            }
            return;
        }
        self.child_looks += 1;
        let Ok(entries) = std::fs::read_dir(&dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some((agent, kind)) = child_file(&name) else { continue };
            match kind {
                ChildFile::Meta => {
                    let Ok(m) = e.metadata() else { continue };
                    let stamp = (m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
                    let at = m.modified().ok().map(clock::ms);
                    if self.metas.get(&name) == Some(&stamp) {
                        continue;
                    }
                    self.metas.insert(name.clone(), stamp);
                    self.meta_reads += 1;
                    let read = if stamp.0 > META_MAX { MetaRead::Bad } else { read_meta(&e.path()) };
                    self.spy.meta(agent, read, at);
                }
                ChildFile::Transcript => {
                    // Known and not named: unchanged as far as the notices tell (SM1).
                    if named.is_some_and(|n| !n.contains(agent)) && self.tails.contains_key(agent) {
                        continue;
                    }
                    self.read_child(agent, e.path());
                }
            }
        }
    }

    /// Child `agent`'s transcript at `path`: looked at, and read if it changed, in one open (A1:
    /// a `stat` is a file open on Windows, then the read's own was a second).
    fn read_child(&mut self, agent: &str, path: PathBuf) {
        self.child_looks += 1;
        let t = match self.tails.get_mut(agent) {
            Some(t) => {
                if t.path() != path {
                    t.moved_to(path);
                }
                t
            }
            None => self.tails.entry(agent.to_owned()).or_insert_with(|| Tail::new(path, &self.conversation)),
        };
        let opened = match t.look() {
            Look::Changed(opened) => opened,
            Look::Same | Look::Gone => return,
        };
        // Its write time as the look saw it (a file it could not open: as a stat says).
        let at = match &opened {
            Some((_, m)) => Some(clock::ms(m.modified().unwrap_or(SystemTime::UNIX_EPOCH))),
            None => t.stamp().map(|(_, m)| clock::ms(m)),
        };
        if let Ok(mut batch) = t.read_looked(opened) {
            Self::usage_of(&mut self.usage, t, &mut batch);
            if batch.restarted {
                self.spy.child_restarted(agent);
            }
            edited(&batch.events, &mut self.edits);
            self.ran(std::mem::take(&mut batch.checks));
            self.spy.child(agent, &batch.events, at);
            self.touched(Some(agent), &batch);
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

/// What changed in a conversation's files, as the folder watch named it.
pub mod hint {
    /// The lead's transcript (or the conversation's folder: a move).
    pub const LEAD: u32 = 1;
    /// A subagent's meta file, or the `subagents/` folder itself.
    pub const META: u32 = 2;
    /// A subagent's own transcript.
    pub const CHILD: u32 = 4;
    /// Every child's files, not only the ones a notice named (a first read, an overflow, a look
    /// with no notification): never a notice's own bit.
    pub const EVERY: u32 = 8;
    /// Anything (a first read, an overflow, a look with no notification).
    pub const ALL: u32 = LEAD | META | CHILD | EVERY;
}

/// The child whose own transcript `rel` is (a path [`classify`] kept as [`hint::CHILD`]).
fn child_named(rel: &str) -> Option<&str> {
    match child_file(rel.rsplit('\\').next()?)? {
        (id, ChildFile::Transcript) => Some(id),
        _ => None,
    }
}

/// What a change at `rel` (a path under a project folder, `\`-separated, as Windows names it)
/// means for the conversations `convs` there: the conversation and [`hint`] bits, or nothing (the
/// plugin's transcripts, `tool-results/`, a `.tmp` Claude is still writing: dropped before they
/// wake anything).
pub fn classify(rel: &str, convs: &[String]) -> Option<(usize, u32)> {
    let mut parts = rel.split('\\');
    let first = parts.next()?;
    let (second, third, more) = (parts.next(), parts.next(), parts.next());
    if more.is_some() {
        return None;
    }
    let lead = first.strip_suffix(".jsonl");
    let conv = lead.unwrap_or(first);
    let at = convs.iter().position(|c| c == conv)?;
    let bits = match (lead.is_some(), second, third) {
        (true, None, _) => hint::LEAD,
        (false, None, _) => hint::LEAD | hint::META,
        (false, Some("subagents"), None) => hint::META,
        (false, Some("subagents"), Some(name)) => match child_file(name)?.1 {
            ChildFile::Meta => hint::META,
            ChildFile::Transcript => hint::CHILD,
        },
        _ => return None,
    };
    Some((at, bits))
}

/// Whether `new` says something `old` didn't in what the rail must show at once: a child come or
/// gone, a child's state or place, the folded counts, the plan, what the session waits for. A tool
/// count, a child's last call or the lead's call now is not: it waits for [`MINOR_EVERY`].
pub fn significant(old: &SpyState, new: &SpyState) -> bool {
    old.children.len() != new.children.len()
        || old.children.iter().zip(&new.children).any(|(a, b)| a.id != b.id || a.state != b.state || a.depth != b.depth || a.parent != b.parent || a.name != b.name)
        || old.folded != new.folded
        || old.plan != new.plan
        || old.lead.tool.as_ref().and_then(|t| t.waiting.as_ref()) != new.lead.tool.as_ref().and_then(|t| t.waiting.as_ref())
        || old.lead.permission_mode != new.lead.permission_mode
        || (&old.lead.model, &old.lead.effort) != (&new.lead.model, &new.lead.effort)
}

struct Tracked {
    reader: Reader,
    /// Its `projects/` watch for new folders, while its own project folder is not there yet.
    watches: Vec<((PathBuf, Watch), DirWatch)>,
    /// The project folder whose shared watch covers it.
    tree: Option<PathBuf>,
    /// A notification came: read then.
    due: Option<Instant>,
    /// What the notifications since the last read named ([`hint`]).
    hint: u32,
    /// The children whose own transcripts they named (SM1: only those are looked at).
    named: HashSet<String>,
    /// Looked at then with no notification (nothing to watch yet, or a subagent's folder awaited).
    poll_at: Option<Instant>,
    /// A state held back (only minor changes, [`MINOR_EVERY`] not over): sent then.
    send_at: Option<Instant>,
    last_read: Option<Instant>,
    last_sent: Option<Instant>,
    sent: Option<Arc<SpyState>>,
    /// The Spy's [`Spy::version`] when its state was last found equal to `sent`: the same version,
    /// the same state, so a pass neither builds nor compares it (A1, SM1).
    sent_version: Option<u64>,
    /// The process ended (Unix ms): one last read, then it is dropped.
    ending: Option<u64>,
    /// A launched subagent's folder is looked for until then.
    look_until: Option<Instant>,
    /// The first change notice (or the link) since the last read, and the first one in the state
    /// read but not sent yet (for a look with no notice, the read before it): what the next
    /// message has waited in the supervisor since.
    noticed: Option<Instant>,
    unsent_since: Option<Instant>,
    /// Its last [`WAITS_KEPT`] messages, each with how long it waited in the supervisor: from the
    /// first change notice in it to the pass that sent it ([`SpyWatch::waits`]).
    waits: std::collections::VecDeque<(Duration, Arc<SpyState>)>,
    /// The start (Unix ms) of its last read whose records are handed over (0: none yet), and of a
    /// read in this pass whose records are not yet: [`SpyWatch::read_through`].
    read_ms: u64,
    reading_ms: Option<u64>,
}

/// Messages kept per session with their waits (tests: A3 judged by the supervisor's own clock).
const WAITS_KEPT: usize = 8;

impl Tracked {
    fn new(reader: Reader) -> Self {
        Self { reader, watches: Vec::new(), tree: None, due: Some(Instant::now()), hint: hint::ALL, named: HashSet::new(), poll_at: None, send_at: None, last_read: None, last_sent: None, sent: None, sent_version: None, ending: None, look_until: None, noticed: Some(Instant::now()), unsent_since: None, waits: Default::default(), read_ms: 0, reading_ms: None }
    }

    fn next(&self) -> Option<Instant> {
        [self.due, self.poll_at, self.send_at].into_iter().flatten().min()
    }

    /// See [`SpyWatch::read_through`].
    fn read_through(&self) -> Option<u64> {
        let watched = self.tree.is_some() || !self.watches.is_empty();
        let behind = self.reading_ms.is_some() || self.noticed.is_some() || self.due.is_some() || !watched;
        behind.then_some(self.read_ms)
    }
}

/// The reads of a pass are handed over (their records told to the hooks): each session's read
/// counts in [`SpyWatch::read_through`] from now on.
fn handed_over(st: &mut State, read: &[SessionId]) {
    for id in read {
        if let Some(t) = st.tracked.get_mut(id)
            && let Some(ms) = t.reading_ms.take()
        {
            t.read_ms = ms;
        }
    }
}

/// A project folder's shared watch: the conversations it covers, and what each changed since the
/// watch thread last said.
#[derive(Default)]
struct Folder {
    convs: Vec<String>,
    /// Each a conversation, what changed, and the child whose own transcript it was.
    hits: Vec<(String, u32, Option<String>)>,
}

#[derive(Default)]
struct State {
    tracked: HashMap<SessionId, Tracked>,
    /// One watch per project folder, whatever the number of its sessions.
    trees: HashMap<PathBuf, (WatchId, Arc<Mutex<Folder>>)>,
    started: bool,
    stop: bool,
    /// Files read by readers already dropped (a test's counter).
    reads_done: u64,
    /// The last pass that sent counts and calls only (any session's): the next is MINOR_EVERY on,
    /// for every session at once (SM1).
    minor_last: Option<Instant>,
    /// Reads (refreshes) and messages so far (tests' counters).
    refreshes: u64,
    sends: u64,
    /// A session's project folder (or the sessions) may have changed since the shared watches were
    /// last brought up to date: only then are they looked at again, not at each pass (A1).
    trees_stale: bool,
    /// Times the shared watches were brought up to date (a test's counter).
    tree_passes: u64,
}

/// Told each session's new state (outside the watch's lock).
pub type Report = Box<dyn Fn(SessionId, SpyState) + Send + Sync>;
/// Told the new states of one pass together, in one call (outside the watch's lock): SM1, a
/// page's one message for them.
pub type ReportMany = Box<dyn Fn(Vec<(SessionId, Arc<SpyState>)>) + Send + Sync>;

/// Told each file an edit call named (outside the watch's lock): the repo watcher's `touched`.
pub type EditHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Told each tab whose Spy state changed (after its watchers are): the review marks.
pub type ChangeHook = Arc<dyn Fn(SessionId) + Send + Sync>;
/// Told each session's [`Touched`] files, in order (outside the watch's lock): the collision radar's.
pub type TouchHook = Arc<dyn Fn(SessionId, Vec<Touched>) + Send + Sync>;
/// Told the usage records the reads found, per file read (outside the watch's lock): the usage
/// reader's.
pub type UsageHook = Arc<dyn Fn(Vec<crate::usage::reader::SpyUsage>) + Send + Sync>;
/// Told the prompts each session's lead transcript recorded, in order (outside the watch's lock):
/// the composer's receipts (the controller plan, M1.2).
pub type PromptHook = Arc<dyn Fn(SessionId, Vec<super::tail::Prompt>) + Send + Sync>;
/// Told the build and test runs each session's agents started or ended, in order (outside the
/// watch's lock): the checks' book (the Spy plan, Task 11).
pub type CheckHook = Arc<dyn Fn(SessionId, Vec<crate::checks::Run>) + Send + Sync>;
/// Told that a pass read some sessions' files and handed their records to the other hooks (outside
/// the watch's lock, after them): the collision radar, whose L2 judgement may wait for it.
pub type ReadHook = Arc<dyn Fn() + Send + Sync>;

/// The thread that reads linked sessions' files as they change (see the module docs).
pub struct SpyWatch {
    state: Mutex<State>,
    wake: Condvar,
    report: ReportMany,
    on_edit: Mutex<Option<EditHook>>,
    on_touch: Mutex<Option<TouchHook>>,
    on_usage: Mutex<Option<UsageHook>>,
    on_prompt: Mutex<Option<PromptHook>>,
    on_checks: Mutex<Option<CheckHook>>,
    on_read: std::sync::OnceLock<ReadHook>,
    /// The folder watches (`ReadDirectoryChangesW`, named changes), made on first use. Added and
    /// removed only outside `state`'s lock: its thread takes that lock to tell a change.
    fs: std::sync::OnceLock<Arc<FsWatcher>>,
}

/// Runs `f`; `None`, and a line in the log, if it panicked: one tab's file that some reader can't take ends
/// that read alone, never the thread every tab's watch is on (found 2026-12-29).
fn contained<T>(what: &str, f: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|_| eprintln!("claude-spy: {what} panicked; going on")).ok()
}

impl SpyWatch {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn new(report: Report) -> Arc<Self> {
        Self::new_many(Box::new(move |states| {
            for (id, s) in states {
                report(id, Arc::unwrap_or_clone(s));
            }
        }))
    }

    /// [`Self::new`], told each pass's states in one call.
    pub fn new_many(report: ReportMany) -> Arc<Self> {
        Arc::new(Self { state: Mutex::default(), wake: Condvar::new(), report, on_edit: Mutex::default(), on_touch: Mutex::default(), on_usage: Mutex::default(), on_prompt: Mutex::default(), on_checks: Mutex::default(), on_read: std::sync::OnceLock::new(), fs: std::sync::OnceLock::new() })
    }

    /// From now on, `hook` is told each file the sessions' edit calls name.
    pub fn on_edit(&self, hook: EditHook) {
        *self.on_edit.lock().unwrap() = Some(hook);
    }

    /// From now on, `hook` is told the files each session's agents write ([`Touched`]).
    pub fn on_touch(&self, hook: TouchHook) {
        *self.on_touch.lock().unwrap() = Some(hook);
    }

    /// From now on, `hook` is told the usage records each read found (the usage reader's).
    pub fn on_usage(&self, hook: UsageHook) {
        *self.on_usage.lock().unwrap() = Some(hook);
    }

    /// From now on, `hook` is told the prompts each session's lead transcript records.
    pub fn on_prompt(&self, hook: PromptHook) {
        *self.on_prompt.lock().unwrap() = Some(hook);
    }

    /// From now on, `hook` is told the build and test runs each session's agents start or end.
    pub fn on_checks(&self, hook: CheckHook) {
        *self.on_checks.lock().unwrap() = Some(hook);
    }

    /// From now on, `hook` is told each pass that read files, once their records are handed over
    /// (the radar's: [`Self::read_through`] may have moved). Set once.
    pub fn on_read(&self, hook: ReadHook) {
        let _ = self.on_read.set(hook);
    }

    /// How far the Spy has read each of `ids`' files (the collision radar's L2 judgement waits for
    /// it): `None` when every change its notices named is read and its records handed over (or the
    /// session isn't followed), else `Some(t)`: every record written before `t` (Unix ms, the start
    /// of its last read handed over; 0 if none) is handed over, and more may wait. A tab with
    /// nothing watched yet can't be told of a change, so it is never `None`.
    pub fn read_through(&self, ids: &[SessionId]) -> Vec<Option<u64>> {
        let st = self.lock();
        ids.iter().map(|id| st.tracked.get(id).and_then(Tracked::read_through)).collect()
    }

    /// Spies on tab `id`'s conversation `conversation` from now on (a new conversation replaces
    /// the one it had: `/clear` starts with no children, S7).
    pub fn follow(self: &Arc<Self>, id: SessionId, claude: &Path, conversation: &str, cwd: Option<String>, process_start: Option<u64>) {
        self.follow_in(id, claude, conversation, cwd, None, process_start);
    }

    /// [`Self::follow`], with the tab's own worktree `own` (an isolated tab's: see [`Reader::set_own`]).
    pub fn follow_in(self: &Arc<Self>, id: SessionId, claude: &Path, conversation: &str, cwd: Option<String>, own: Option<String>, process_start: Option<u64>) {
        let mut st = self.lock();
        let mut old = None;
        st.trees_stale = true;
        match st.tracked.get_mut(&id) {
            // The same conversation, still followed (one whose process ended and is followed again,
            // a shell tab's Claude started again with `--continue`, starts over).
            Some(t) if t.reader.conversation() == conversation && t.ending.is_none() => {
                t.reader.set_cwd(cwd);
                t.reader.set_own(own);
                t.hint = hint::ALL;
                t.due.get_or_insert_with(Instant::now);
                t.noticed.get_or_insert_with(Instant::now);
            }
            _ => {
                let mut r = Reader::new(claude, conversation, cwd, process_start);
                r.set_own(own);
                old = st.tracked.insert(id, Tracked::new(r));
                if let Some(o) = &old {
                    st.reads_done += o.reader.reads();
                }
            }
        }
        if !st.started {
            st.started = true;
            let me = Arc::clone(self);
            if std::thread::Builder::new().name("claude-spy".into()).spawn(move || {
                // `run` returns when it is stopped; whatever else ended it, it starts over.
                while contained("the watch", || Arc::clone(&me).run()).is_none() {
                    std::thread::sleep(DEBOUNCE);
                }
            }).is_err() {
                st.started = false;
            }
        }
        drop(st);
        drop(old); // its watches, outside the lock (a watch's thread takes it to notify)
        self.wake.notify_one();
    }

    /// What tab `id`'s pid file says it waits for, or nothing.
    pub fn waiting(&self, id: SessionId, what: Option<String>) {
        let mut st = self.lock();
        let woke = match st.tracked.get_mut(&id) {
            Some(t) => t.reader.spy.waiting(what) && mark(t, Instant::now(), 0),
            None => false,
        };
        drop(st);
        if woke {
            self.wake.notify_one();
        }
    }

    /// Tab `id`'s process ended at `at` (Unix ms).
    pub fn ended(&self, id: SessionId, at: u64) {
        let mut st = self.lock();
        if let Some(t) = st.tracked.get_mut(&id) {
            t.ending = Some(at);
            t.hint = hint::ALL;
            t.due = Some(Instant::now());
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Child `child`'s last tool calls in tab `id`'s conversation.
    pub fn detail(&self, id: SessionId, child: &str) -> Option<Vec<ToolNow>> {
        self.lock().tracked.get(&id).and_then(|t| t.reader.spy.detail(child))
    }

    /// Child `child`'s own transcript in tab `id`'s conversation, and that conversation.
    pub fn child_file(&self, id: SessionId, child: &str) -> Option<(PathBuf, String)> {
        let st = self.lock();
        let r = &st.tracked.get(&id)?.reader;
        Some((r.tails.get(child)?.path().to_owned(), r.conversation.clone()))
    }

    /// Files read so far, by every reader.
    pub fn reads(&self) -> u64 {
        let st = self.lock();
        st.reads_done + st.tracked.values().map(|t| t.reader.reads()).sum::<u64>()
    }

    /// Tab `id`'s last messages, each with how long it waited in the supervisor: from the first
    /// change notice in it (the watch's thread told of the files, or the tab's link; for a look
    /// with no notice, the read before it) to the pass that sent it. The files' writes reaching the notice, and the
    /// message reaching a client, are not in it.
    pub fn waits(&self, id: SessionId) -> Vec<(Duration, SpyState)> {
        self.lock().tracked.get(&id).map(|t| t.waits.iter().map(|(d, s)| (*d, SpyState::clone(s))).collect()).unwrap_or_default()
    }

    /// Reads (refreshes of a session's files) and messages so far (tests).
    pub fn counts(&self) -> (u64, u64) {
        let st = self.lock();
        (st.refreshes, st.sends)
    }

    /// Child rows and whole states the passes built so far, over the sessions followed now (a
    /// test's counter: SM1, a pass builds the rows of the children that changed).
    pub fn built(&self) -> (u64, u64) {
        let st = self.lock();
        st.tracked.values().fold((0, 0), |(r, f), t| (r + t.reader.spy.rows_built(), f + t.reader.spy.full_builds()))
    }

    /// Times the shared folder watches were brought up to date (a test's counter: A1, only when a
    /// session's folder may have changed).
    pub fn tree_passes(&self) -> u64 {
        self.lock().tree_passes
    }

    /// Change notifications armed now: the shared folder watches and the new-folder ones (a test's
    /// view: none once every tab has ended).
    pub fn watches(&self) -> usize {
        let st = self.lock();
        st.trees.len() + st.tracked.values().map(|t| t.watches.len()).sum::<usize>()
    }

    pub fn stop(&self) {
        let mut st = self.lock();
        st.stop = true;
        let watches: Vec<_> = st.tracked.values_mut().flat_map(|t| std::mem::take(&mut t.watches)).collect();
        let trees: Vec<WatchId> = st.trees.drain().map(|(_, (w, _))| w).collect();
        drop(st);
        drop(watches);
        if let Some(fs) = self.fs.get() {
            for w in trees {
                fs.remove(w);
            }
        }
        self.wake.notify_one();
    }

    fn fs(&self) -> &Arc<FsWatcher> {
        self.fs.get_or_init(|| Arc::new(FsWatcher::named("fs-watch-spy")))
    }

    fn run(self: Arc<Self>) {
        let me = Arc::downgrade(&self);
        let mut st = self.lock();
        loop {
            if st.stop {
                return;
            }
            let now = Instant::now();
            let now_ms = clock::now_ms();
            let mut out = Vec::new();
            let mut gone = Vec::new();
            let mut read_now: Vec<SessionId> = Vec::new();
            let mut dropped: Vec<((PathBuf, Watch), DirWatch)> = Vec::new();
            let mut edits = Vec::new();
            let mut touches = Vec::new();
            let mut usage = Vec::new();
            let mut prompts = Vec::new();
            let mut runs = Vec::new();
            let mut refreshes = 0;
            let mut trees_stale = false;
            // The shared clock of counts and calls: the next pass that may send them.
            let minor_from = st.minor_last.map(|l| l + MINOR_EVERY);
            let mut minor_sent = false;
            for (&id, t) in st.tracked.iter_mut() {
                if !t.next().is_some_and(|d| d <= now) {
                    continue;
                }
                let read = t.due.is_some_and(|d| d <= now) || t.poll_at.is_some_and(|p| p <= now);
                if read {
                    let h = std::mem::take(&mut t.hint);
                    t.due = None;
                    t.poll_at = None;
                    // A look with no notice (a subagent's folder awaited) found what changed since
                    // the read before it, at the latest.
                    if let Some(n) = t.noticed.take().or(t.last_read) {
                        t.unsent_since.get_or_insert(n);
                    }
                    t.last_read = Some(now);
                    t.reading_ms = Some(now_ms);
                    read_now.push(id);
                    refreshes += 1;
                    // What the watch named, only: a lead's call reads the lead, a child's that
                    // child's transcript (SM1), a meta file's the folder's listing. Nothing named
                    // (a look, a fact): everything.
                    let h = if h == 0 { hint::ALL } else { h };
                    let named = std::mem::take(&mut t.named);
                    contained("reading a tab's files", || t.reader.refresh_hinted(h, &named));
                    edits.extend(t.reader.take_edits());
                    let touched = t.reader.take_touches();
                    if !touched.is_empty() {
                        touches.push((id, touched));
                    }
                    usage.extend(t.reader.take_usage());
                    let said = t.reader.take_prompts();
                    if !said.is_empty() {
                        prompts.push((id, said));
                    }
                    let ran = t.reader.take_runs();
                    if !ran.is_empty() {
                        runs.push((id, ran));
                    }
                    if let Some(at) = t.ending {
                        t.reader.spy.ended(at);
                        gone.push(id);
                    }
                    let tree = t.tree.clone();
                    dropped.extend(rewatch(&me, id, t));
                    trees_stale |= t.tree != tree || t.ending.is_some();
                    // Looked at again with no notification: a subagent's folder awaited (for
                    // LOOK_FOR at most), or a tab with nothing to watch yet.
                    let watched = t.tree.is_some() || !t.watches.is_empty();
                    if t.ending.is_none() && !watched && t.reader.expects_folder() {
                        let until = *t.look_until.get_or_insert(now + LOOK_FOR);
                        t.poll_at = (now < until).then_some(now + DEBOUNCE);
                    } else {
                        t.look_until = None;
                    }
                    if t.ending.is_none() && !watched && t.poll_at.is_none() {
                        t.poll_at = Some(now + LOOK);
                    }
                }
                // Nothing new since the state found equal to the one sent: neither built nor compared.
                let version = t.reader.spy.version();
                if t.sent_version == Some(version) {
                    t.send_at = None;
                    t.unsent_since = None;
                    continue;
                }
                // Kept by the Spy: only the rows of the children that changed are built (SM1).
                let state = t.reader.spy.current();
                if t.sent.as_deref() == Some(state) {
                    t.sent_version = Some(version);
                    t.send_at = None;
                    t.unsent_since = None;
                    continue;
                }
                // A state change at once (no sooner than COALESCE after the last message); counts
                // and calls at most once every MINOR_EVERY, on one clock for every session (SM1:
                // their states go out in one pass, one batched message).
                let urgent = t.ending.is_some() || t.sent.as_deref().is_none_or(|old| significant(old, state));
                // The last state of an ended session goes now: its entry is dropped in this pass.
                let earliest = t.last_sent.filter(|_| t.ending.is_none()).map(|l| if urgent { l + COALESCE } else { minor_from.map_or(l + COALESCE, |m| m.max(l + COALESCE)) });
                match earliest {
                    // (A due `send_at` is replaced: the shared clock may have moved on since.)
                    Some(e) if e > now => t.send_at = Some(t.send_at.filter(|s| *s > now).map_or(e, |s| s.min(e))),
                    _ => {
                        minor_sent |= !urgent;
                        t.send_at = None;
                        // One copy, shared by what was sent, the waits kept and the message.
                        let state = Arc::new(state.clone());
                        t.sent = Some(Arc::clone(&state));
                        t.sent_version = Some(version);
                        t.last_sent = Some(now);
                        let waited = t.unsent_since.take().map_or(Duration::ZERO, |n| now.saturating_duration_since(n));
                        if t.waits.len() == WAITS_KEPT {
                            t.waits.pop_front();
                        }
                        t.waits.push_back((waited, Arc::clone(&state)));
                        out.push((id, state));
                    }
                }
            }
            if minor_sent {
                st.minor_last = Some(now);
            }
            st.refreshes += refreshes;
            st.sends += out.len() as u64;
            let mut ended = Vec::new();
            for id in gone {
                if let Some(t) = st.tracked.remove(&id) {
                    st.reads_done += t.reader.reads();
                    ended.push(t);
                }
            }
            st.trees_stale |= trees_stale;
            let (add, remove) = if std::mem::take(&mut st.trees_stale) {
                st.tree_passes += 1;
                trees_wanted(&mut st)
            } else {
                (Vec::new(), Vec::new())
            };
            if !out.is_empty() || !dropped.is_empty() || !ended.is_empty() || !edits.is_empty() || !touches.is_empty() || !usage.is_empty() || !prompts.is_empty() || !runs.is_empty() || !add.is_empty() || !remove.is_empty() || (!read_now.is_empty() && self.on_read.get().is_some()) {
                drop(st);
                // Watches are dropped, added and removed outside the lock: a watch's thread takes it
                // to notify.
                drop(dropped);
                drop(ended);
                let fs = Arc::clone(self.fs());
                for w in remove {
                    fs.remove(w);
                }
                let mut added = Vec::new();
                for (dir, folder) in add {
                    let (f1, f2, me2, d2) = (Arc::clone(&folder), Arc::clone(&folder), me.clone(), dir.clone());
                    let filter: crate::repo::fs_watch::Classify = Box::new(move |rel| {
                        let mut f = f1.lock().unwrap();
                        let Some((at, bits)) = classify(rel, &f.convs) else { return 0 };
                        let conv = f.convs[at].clone();
                        let child = (bits == hint::CHILD).then(|| child_named(rel)).flatten().map(str::to_owned);
                        f.hits.push((conv, bits, child));
                        bits
                    });
                    let on_change: crate::repo::fs_watch::OnChange = Box::new(move |bits| {
                        let hits = std::mem::take(&mut f2.lock().unwrap().hits);
                        notify(&me2, &d2, bits, &hits);
                    });
                    match fs.add(&dir, filter, on_change) {
                        Ok(w) => added.push((dir, Some(w), folder)),
                        Err(_) => added.push((dir, None, folder)),
                    }
                }
                if !out.is_empty() {
                    contained("telling the states", || (self.report)(out));
                }
                let hook = self.on_edit.lock().unwrap().clone();
                if let Some(hook) = hook {
                    for path in &edits {
                        contained("the edits' hook", || hook(path));
                    }
                }
                let hook = self.on_touch.lock().unwrap().clone();
                if let Some(hook) = hook {
                    for (id, t) in touches {
                        contained("the radar's hook", || hook(id, t));
                    }
                }
                let hook = self.on_usage.lock().unwrap().clone();
                if let Some(hook) = hook
                    && !usage.is_empty()
                {
                    contained("the usage hook", || hook(usage));
                }
                let hook = self.on_prompt.lock().unwrap().clone();
                if let Some(hook) = hook {
                    for (id, p) in prompts {
                        contained("the prompts' hook", || hook(id, p));
                    }
                }
                let hook = self.on_checks.lock().unwrap().clone();
                if let Some(hook) = hook {
                    for (id, r) in runs {
                        contained("the checks' hook", || hook(id, r));
                    }
                }
                st = self.lock();
                handed_over(&mut st, &read_now);
                for (dir, w, folder) in added {
                    let now = Instant::now();
                    let Some(w) = w else {
                        // Not watchable (gone since): looked at again in a while, not at once.
                        for t in st.tracked.values_mut().filter(|t| t.tree.as_ref() == Some(&dir)) {
                            t.tree = None;
                            t.poll_at = Some(now + LOOK);
                        }
                        st.trees_stale = true;
                        continue;
                    };
                    // Read once more: a change between the read and the watch's arming is not lost.
                    for t in st.tracked.values_mut().filter(|t| t.tree.as_ref() == Some(&dir)) {
                        mark(t, now, hint::ALL);
                    }
                    st.trees.insert(dir, (w, folder));
                }
                if !read_now.is_empty()
                    && let Some(hook) = self.on_read.get().cloned()
                {
                    drop(st);
                    contained("the read hook", || hook());
                    st = self.lock();
                }
                continue;
            }
            handed_over(&mut st, &read_now);
            let now = Instant::now();
            let next = st.tracked.values().filter_map(Tracked::next).min();
            if next.is_some_and(|n| n <= now) {
                continue;
            }
            st = match next {
                Some(at) => self.wake.wait_timeout(st, at.saturating_duration_since(now)).unwrap_or_else(|e| e.into_inner()).0,
                None => self.wake.wait(st).unwrap_or_else(|e| e.into_inner()),
            };
        }
    }
}

/// The shared folder watches the tracked sessions need now: the ones to add (with the
/// conversations each covers) and to remove; the conversation lists of the ones kept, brought up to
/// date (the watch's filter reads them).
#[allow(clippy::type_complexity)]
fn trees_wanted(st: &mut State) -> (Vec<(PathBuf, Arc<Mutex<Folder>>)>, Vec<WatchId>) {
    let mut want: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for t in st.tracked.values().filter(|t| t.ending.is_none()) {
        if let Some(dir) = &t.tree {
            want.entry(dir.clone()).or_default().push(t.reader.conversation().to_owned());
        }
    }
    let gone: Vec<PathBuf> = st.trees.keys().filter(|d| !want.contains_key(*d)).cloned().collect();
    let remove = gone.into_iter().filter_map(|d| st.trees.remove(&d)).map(|(w, _)| w).collect();
    let mut add = Vec::new();
    for (dir, convs) in want {
        match st.trees.get(&dir) {
            Some((_, folder)) => folder.lock().unwrap().convs = convs,
            None => add.push((dir, Arc::new(Mutex::new(Folder { convs, hits: Vec::new() })))),
        }
    }
    (add, remove)
}

/// A notification (or a fact) for `t`, naming `bits` ([`hint`]; 0: a fact, nothing to read but
/// the state): read [`DEBOUNCE`] from now, and no sooner than [`COALESCE`] after the last read, or
/// [`MINOR_EVERY`] when only a child's transcript changed (its calls and counts). Whether the watch
/// thread must wake for it (a read newly due).
fn mark(t: &mut Tracked, now: Instant, bits: u32) -> bool {
    t.hint |= bits;
    t.noticed.get_or_insert(now);
    let pace = if t.hint & !hint::CHILD == 0 && t.hint != 0 { MINOR_EVERY } else { COALESCE };
    let mut at = now + DEBOUNCE;
    if let Some(last) = t.last_read {
        at = at.max(last + pace);
    }
    match t.due {
        Some(d) if d <= at => false,
        _ => {
            t.due = Some(at);
            true
        }
    }
}

/// `t`'s watches now: its project folder's shared watch (`t.tree`, made by the run loop), or, while
/// that folder is not there yet, a watch on `projects/` for new folders. None once it is ending.
/// The new-folder watches it no longer needs are returned, to be dropped outside the lock.
fn rewatch(me: &Weak<SpyWatch>, id: SessionId, t: &mut Tracked) -> Vec<((PathBuf, Watch), DirWatch)> {
    let want = if t.ending.is_some() { Vec::new() } else { t.reader.folders() };
    t.tree = want.iter().find(|(_, h)| *h == Watch::Tree).map(|(p, _)| p.clone());
    let want: Vec<(PathBuf, Watch)> = want.into_iter().filter(|(_, h)| *h == Watch::NewFolders).collect();
    let (keep, stale): (Vec<_>, Vec<_>) = std::mem::take(&mut t.watches).into_iter().partition(|(p, _)| want.contains(p));
    t.watches = keep;
    for (dir, how) in want {
        if t.watches.iter().any(|((p, h), _)| *p == dir && *h == how) {
            continue;
        }
        let me = me.clone();
        if let Ok(w) = DirWatch::start_folders(&dir, FALLBACK, FALLBACK, move || notify_one(&me, id)) {
            t.watches.push(((dir, how), w));
        }
    }
    stale
}

/// The shared watch of project folder `dir` saw `hits` (each a conversation and what changed), or
/// lost track (`bits` has [`OVERFLOW`] or [`GONE`]: every conversation there is read in full).
fn notify(me: &Weak<SpyWatch>, dir: &Path, bits: u32, hits: &[(String, u32, Option<String>)]) {
    let Some(w) = me.upgrade() else { return };
    let mut st = w.lock();
    let now = Instant::now();
    let mut woke = false;
    let all = bits & (OVERFLOW | GONE) != 0;
    for t in st.tracked.values_mut().filter(|t| t.tree.as_deref() == Some(dir)) {
        let mut mine = 0;
        for (_, b, child) in hits.iter().filter(|(c, _, _)| c == t.reader.conversation()) {
            mine |= b;
            match child {
                Some(a) => {
                    t.named.insert(a.clone());
                }
                // A child's transcript with no name (never, by `classify`): every child.
                None if *b & hint::CHILD != 0 => mine |= hint::EVERY,
                None => {}
            }
        }
        let named = if all { hint::ALL } else { mine };
        if named != 0 {
            woke |= mark(t, now, named);
        }
    }
    drop(st);
    if woke {
        w.wake.notify_one();
    }
}

/// `projects/` saw a folder made: session `id` looks for its own again.
fn notify_one(me: &Weak<SpyWatch>, id: SessionId) {
    if let Some(w) = me.upgrade() {
        let mut st = w.lock();
        let woke = st.tracked.get_mut(&id).is_some_and(|t| mark(t, Instant::now(), hint::ALL));
        drop(st);
        if woke {
            w.wake.notify_one();
        }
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
    last: Mutex<HashMap<SessionId, Arc<SpyState>>>,
    /// Each with whether it takes a pass's states batched ([`SpyHub::listen_as`]).
    listeners: Mutex<Vec<(Arc<Backlog>, bool)>>,
    /// Each Claude tab's Claude folder and process start (Unix ms), from its spawn.
    tabs: Mutex<HashMap<SessionId, (PathBuf, Option<u64>)>>,
    /// Each isolated tab's own worktree folder (see [`SpyHub::own_worktree`]).
    own: Mutex<HashMap<SessionId, String>>,
    on_change: Mutex<Option<ChangeHook>>,
    /// Told each tab's state as published (the playbook runner's children and permission mode).
    on_state: Mutex<Option<StateHook>>,
    /// M8: adds what the hooks know (an agent's row before its meta file, its result, files and
    /// tokens) to a state before it goes out ([`SpyHub::decorate`]).
    decorate: Mutex<Option<Decorate>>,
    /// Each tab's last state as the Spy made it, before [`Self::decorate`]: sent again, decorated
    /// anew, when the hooks change ([`SpyHub::refresh`]).
    raw: Mutex<HashMap<SessionId, Arc<SpyState>>>,
}

/// M8: a tab's state with the hooks' facts added; `None`: unchanged.
pub type Decorate = Arc<dyn Fn(SessionId, &SpyState) -> Option<SpyState> + Send + Sync>;

/// What [`SpyHub::on_state`] is told: a tab and its state as published.
pub type StateHook = Arc<dyn Fn(SessionId, &SpyState) + Send + Sync>;

impl SpyHub {
    pub fn new() -> Arc<Self> {
        Arc::new_cyclic(|me: &Weak<SpyHub>| {
            let hub = me.clone();
            let watch = SpyWatch::new_many(Box::new(move |states| {
                if let Some(h) = hub.upgrade() {
                    h.publish(states);
                }
            }));
            SpyHub { watch, last: Mutex::default(), listeners: Mutex::default(), tabs: Mutex::default(), own: Mutex::default(), on_change: Mutex::default(), on_state: Mutex::default(), decorate: Mutex::default(), raw: Mutex::default() }
        })
    }

    /// Claude tab `id` started: its Claude folder, and its process's creation time (FILETIME ticks).
    pub fn claude_tab(&self, id: SessionId, claude: &Path, proc_start: u64) {
        self.tabs.lock().unwrap().insert(id, (claude.to_path_buf(), filetime_ms(proc_start)));
    }

    /// Isolated tab `id`'s own worktree folder (`claude --worktree`): while it runs, its transcript
    /// may be under that folder's project folder rather than its link's (the Chief of Staff's E2E
    /// run 2: a worktree lead's receipts said "not seen in the transcript"). Told before its link.
    pub fn own_worktree(&self, id: SessionId, dir: Option<String>) {
        if let Some(d) = dir {
            self.own.lock().unwrap().insert(id, d);
        }
    }

    /// Tab `id`'s link: conversation `conversation`, in `cwd`.
    pub fn linked(&self, id: SessionId, conversation: &str, cwd: Option<String>) {
        let Some((claude, start)) = self.tabs.lock().unwrap().get(&id).cloned() else { return };
        let own = self.own.lock().unwrap().get(&id).cloned();
        self.watch.follow_in(id, &claude, conversation, cwd, own, start);
    }

    pub fn waiting(&self, id: SessionId, what: Option<String>) {
        self.watch.waiting(id, what);
    }

    /// From now on, `hook` is told each file the sessions' edit calls name (the repo watcher's
    /// `touched`, wired by the server).
    pub fn on_edit(&self, hook: EditHook) {
        self.watch.on_edit(hook);
    }

    /// From now on, `hook` is told the files each session's agents write (the collision radar's).
    pub fn on_touch(&self, hook: TouchHook) {
        self.watch.on_touch(hook);
    }

    /// From now on, `hook` is told the usage records the Spy's reads found (the usage reader's).
    pub fn on_usage(&self, hook: UsageHook) {
        self.watch.on_usage(hook);
    }

    /// From now on, `hook` is told the prompts each session's lead transcript records (the
    /// composer's receipts).
    pub fn on_prompt(&self, hook: PromptHook) {
        self.watch.on_prompt(hook);
    }

    /// From now on, `hook` is told the build and test runs each tab's agents start or end.
    pub fn on_checks(&self, hook: CheckHook) {
        self.watch.on_checks(hook);
    }

    /// See [`SpyWatch::on_read`].
    pub fn on_read(&self, hook: ReadHook) {
        self.watch.on_read(hook);
    }

    /// See [`SpyWatch::read_through`].
    pub fn read_through(&self, ids: &[SessionId]) -> Vec<Option<u64>> {
        self.watch.read_through(ids)
    }

    /// Tab `id`'s process ended.
    pub fn ended(&self, id: SessionId) {
        if self.tabs.lock().unwrap().remove(&id).is_some() {
            self.watch.ended(id, clock::now_ms());
        }
    }

    /// From now on, `hook` is told each tab whose state changed (the review marks).
    pub fn on_change(&self, hook: ChangeHook) {
        *self.on_change.lock().unwrap() = Some(hook);
    }

    /// From now on, `hook` is told each tab's state as it is published (the playbook runner's).
    pub fn on_state(&self, hook: StateHook) {
        *self.on_state.lock().unwrap() = Some(hook);
    }

    /// M8: from now on, each state is decorated before it goes out (once; a second is ignored).
    pub fn decorate(&self, f: Decorate) {
        let mut d = self.decorate.lock().unwrap();
        if d.is_none() {
            *d = Some(f);
        }
    }

    /// M8: tab `id`'s last state, decorated anew and sent again (the hooks changed what they add).
    /// Nothing for a tab the Spy has no state for.
    pub fn refresh(&self, id: SessionId) {
        let raw = self.raw.lock().unwrap().get(&id).cloned();
        if let Some(raw) = raw {
            self.publish(vec![(id, raw)]);
        }
    }

    /// The states of one pass: each to the hooks and to every listener, as one `spies` to a
    /// batched one when there are several (SM1).
    fn publish(&self, states: Vec<(SessionId, Arc<SpyState>)>) {
        let decorate = self.decorate.lock().unwrap().clone();
        let states: Vec<(SessionId, Arc<SpyState>)> = {
            let mut raw = self.raw.lock().unwrap();
            states
                .into_iter()
                .map(|(id, s)| {
                    raw.insert(id, Arc::clone(&s));
                    let d = decorate.as_ref().and_then(|f| f(id, &s)).map(Arc::new);
                    (id, d.unwrap_or(s))
                })
                .collect()
        };
        let hook = self.on_state.lock().unwrap().clone();
        if let Some(h) = hook {
            for (id, state) in &states {
                h(*id, state);
            }
        }
        {
            let mut last = self.last.lock().unwrap();
            for (id, state) in &states {
                last.insert(*id, Arc::clone(state));
            }
        }
        {
            let mut listeners = self.listeners.lock().unwrap();
            listeners.retain(|(b, _)| !b.is_finished());
            for (b, batched) in listeners.iter() {
                if *batched && states.len() > 1 {
                    b.send(ServerMsg::Spies { spies: states.iter().map(|(id, s)| kaava_ipc::SpyOf { session_id: *id, spy: SpyState::clone(s) }).collect() });
                } else {
                    for (id, state) in &states {
                        b.send(ServerMsg::Spy { session_id: *id, spy: Box::new(SpyState::clone(state)) });
                    }
                }
            }
        }
        let hook = self.on_change.lock().unwrap().clone();
        if let Some(h) = hook {
            for (id, _) in &states {
                h(*id);
            }
        }
    }

    /// Another agent's tab's state (Codex's Spy, `agents::codex::spy`), told as a Claude tab's is.
    pub fn publish_other(&self, id: SessionId, state: SpyState) {
        self.publish(vec![(id, Arc::new(state))]);
    }

    /// Every state from now on goes to `backlog`, after every one known now.
    pub fn listen(&self, backlog: &Arc<Backlog>) {
        self.listen_as(backlog, false);
    }

    /// [`Self::listen`]; `batched`: a pass's states together in one [`ServerMsg::Spies`] (the
    /// known ones too, when there are several).
    pub fn listen_as(&self, backlog: &Arc<Backlog>, batched: bool) {
        let last = self.last.lock().unwrap();
        let mut listeners = self.listeners.lock().unwrap();
        let mut known: Vec<_> = last.iter().collect();
        known.sort_by_key(|(id, _)| **id);
        if batched && known.len() > 1 {
            backlog.send(ServerMsg::Spies { spies: known.iter().map(|(id, s)| kaava_ipc::SpyOf { session_id: **id, spy: SpyState::clone(s) }).collect() });
        } else {
            for (id, s) in known {
                backlog.send(ServerMsg::Spy { session_id: *id, spy: Box::new(SpyState::clone(s)) });
            }
        }
        listeners.push((Arc::clone(backlog), batched));
    }

    /// Tab `id`'s lead's tool call now, as last published (a Needs you's push names it).
    pub fn lead_tool(&self, id: SessionId) -> Option<kaava_ipc::ToolNow> {
        self.last.lock().unwrap().get(&id).and_then(|s| s.lead.tool.clone())
    }

    /// Tab `id` is gone (closed): its last state is forgotten.
    pub fn removed(&self, id: SessionId) {
        self.last.lock().unwrap().remove(&id);
        self.raw.lock().unwrap().remove(&id);
    }

    /// See [`SpyWatch::child_file`].
    pub fn child_file(&self, id: SessionId, child: &str) -> Option<(PathBuf, String)> {
        self.watch.child_file(id, child)
    }

    /// Every tab's last state.
    pub fn states(&self) -> Vec<(SessionId, Arc<SpyState>)> {
        self.last.lock().unwrap().iter().map(|(id, s)| (*id, Arc::clone(s))).collect()
    }

    /// The answer to `spy_detail`.
    pub fn detail(&self, id: SessionId, child: &str) -> ServerMsg {
        ServerMsg::SpyDetail { session_id: id, child: child.to_owned(), tools: self.watch.detail(id, child).unwrap_or_default() }
    }

    pub fn reads(&self) -> u64 {
        self.watch.reads()
    }

    /// See [`SpyWatch::waits`].
    pub fn waits(&self, id: SessionId) -> Vec<(Duration, SpyState)> {
        self.watch.waits(id)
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
    use kaava_ipc::ChildState;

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

    /// A1: a read of a working tab's lead stats its transcript once (was twice: is it there, did it
    /// change), and its folder not at all while the transcript is seen in it; a transcript gone is
    /// looked for again, and its folder looked at again.
    #[test]
    fn a_lead_read_stats_its_transcript_once_and_its_folder_not_at_all() {
        use std::io::Write;
        let claude = tempfile::tempdir().unwrap();
        let cwd = r"C:\work\App";
        let dir = claude.path().join("projects").join(folder::encode(cwd));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c.jsonl");
        let line = r#"{"type":"assistant","sessionId":"c","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#;
        std::fs::write(&path, format!("{line}\n")).unwrap();
        let mut r = Reader::new(claude.path(), "c", Some(cwd.into()), None);
        r.refresh_parts(true, false);
        assert!(r.transcript().is_some(), "found");
        let _ = r.folders();
        let (base, reads, opens) = (r.stats(), r.reads(), r.lead_opens());
        let calls = |r: &Reader| r.spy.state().lead.tools;
        let before = calls(&r);
        for n in 0..3 {
            std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{line}\n").as_bytes()).unwrap();
            r.refresh_parts(true, false);
            assert_eq!(r.folders(), vec![(dir.clone(), Watch::Tree)]);
            assert_eq!((r.stats() - base, r.reads() - reads), (n + 1, n + 1), "a read: one look, one read");
            assert_eq!(r.lead_opens() - opens, n + 1, "a changed transcript's look and read are one open (A1)");
        }
        assert_eq!(calls(&r), before + 3, "each appended call read");
        // Unchanged: one open, no read.
        r.refresh_parts(true, false);
        assert_eq!((r.reads() - reads, r.lead_opens() - opens), (3, 4), "an unchanged transcript read, or looked at more than once");
        // Gone (moved, deleted): looked for again, and the folder is looked at again.
        std::fs::remove_file(&path).unwrap();
        r.refresh_parts(true, false);
        let before = r.stats();
        let _ = r.folders();
        assert_eq!(r.stats(), before + 1, "the folder is looked at once its transcript is not seen");
    }

    /// E2E run 2 (2026-11-28): a worktree lead's receipts stayed "Sent · not seen in the
    /// transcript". Its link named the folder it was started from, its transcript was made later
    /// under its worktree's project folder, and the reader, having searched once before it existed,
    /// watched and looked only in the link's. With the tab's own worktree known, that folder is
    /// watched (or `projects/` until it is made) and looked in, and its prompts are read.
    #[test]
    fn a_worktree_tabs_transcript_made_later_under_its_worktrees_folder_is_found_and_read() {
        let claude = tempfile::tempdir().unwrap();
        let (cwd, own) = (r"C:\work\App", r"C:\work\App\.claude\worktrees\kaava-s03-cos-g");
        let main = claude.path().join("projects").join(folder::encode(cwd));
        std::fs::create_dir_all(&main).unwrap();
        let mut r = Reader::new(claude.path(), "c", Some(cwd.into()), None);
        r.set_own(Some(own.into()));
        r.refresh_parts(true, false);
        assert!(r.transcript().is_none());
        assert_eq!(r.folders(), vec![(main.clone(), Watch::Tree), (claude.path().join("projects"), Watch::NewFolders)], "the worktree's folder isn't made yet: projects/ for it");
        let dir = claude.path().join("projects").join(folder::encode(own));
        std::fs::create_dir_all(&dir).unwrap();
        let line = r#"{"type":"user","sessionId":"c","timestamp":"2026-11-28T10:00:00.000Z","message":{"role":"user","content":"ack B01"}}"#;
        std::fs::write(dir.join("c.jsonl"), format!("{line}\n")).unwrap();
        assert_eq!(r.folders(), vec![(main, Watch::Tree), (dir.clone(), Watch::Tree)]);
        r.refresh_parts(true, false);
        assert_eq!(r.transcript(), Some(dir.join("c.jsonl").as_path()), "found where the worktree's transcript is");
        let said = r.take_prompts();
        assert_eq!(said.iter().map(|p| p.hash).collect::<Vec<_>>(), [crate::agents::record::prompt_hash("ack B01")], "its prompt is read for the receipts");
        // No worktree of its own: as before, the link's folder only.
        let plain = Reader::new(claude.path(), "c", Some(cwd.into()), None);
        assert_eq!(plain.folders().len(), 1);
    }

    /// E2E run 3 (2026-11-28): the lead, resumed in its worktree after Load the team, found its
    /// transcript where Claude had moved it on exit (the main checkout's folder); its new lines went
    /// to the worktree's own folder, and the build prompt's receipt stayed "not seen". The tab's own
    /// folder is watched too, and once the transcript is there it is followed and its prompts read.
    #[test]
    fn a_resumed_tabs_transcript_found_where_it_moved_is_followed_into_its_own_folder() {
        let claude = tempfile::tempdir().unwrap();
        let (main, wt) = (r"C:\work\App", r"C:\work\App\.claude\worktrees\kaava-s03-cos-g");
        const C: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
        let file = format!("{C}.jsonl");
        let moved = claude.path().join("projects").join(folder::encode(main));
        std::fs::create_dir_all(&moved).unwrap();
        let old = format!(r#"{{"type":"user","sessionId":"{C}","timestamp":"2026-11-28T10:00:00.000Z","message":{{"role":"user","content":"the interview"}}}}"#);
        std::fs::write(moved.join(&file), format!("{old}\n")).unwrap();
        let mut r = Reader::new(claude.path(), C, Some(wt.into()), None);
        r.refresh_parts(true, false);
        assert_eq!(r.transcript(), Some(moved.join(&file).as_path()), "found by its id where it moved");
        let _ = r.take_prompts();
        assert_eq!(r.folders(), vec![(moved.clone(), Watch::Tree), (claude.path().join("projects"), Watch::NewFolders)], "its own folder isn't made yet: projects/ for it");
        let own = claude.path().join("projects").join(folder::encode(wt));
        std::fs::create_dir_all(&own).unwrap();
        let line = format!(r#"{{"type":"user","sessionId":"{C}","timestamp":"2026-11-28T10:05:00.000Z","message":{{"role":"user","content":"Build the spec"}}}}"#);
        std::fs::write(own.join(&file), format!("{old}\n{line}\n")).unwrap();
        assert_eq!(r.folders(), vec![(moved, Watch::Tree), (own.clone(), Watch::Tree)]);
        r.refresh_parts(true, false);
        assert_eq!(r.transcript(), Some(own.join(&file).as_path()), "followed into its own folder");
        let said: Vec<u64> = r.take_prompts().iter().map(|p| p.hash).collect();
        assert!(said.contains(&crate::agents::record::prompt_hash("Build the spec")), "the build prompt is read for the receipts: {said:?}");
        // There now: one stat a read, as before (A1).
        let base = r.stats();
        r.refresh_parts(true, false);
        assert_eq!(r.stats() - base, 1);
    }

    /// SM1 (2026-11-29: `smart40`'s supervisor +0.33 against `smart4`, its switches level): a read
    /// after one of 40 subagents wrote looks at that one's transcript only, not a stat of each of
    /// the 40 and a listing of their folder. A meta file's change lists the folder, and reads its
    /// own child and new ones only; a first read (or an overflow) still looks at everything.
    #[test]
    fn a_read_after_one_of_40_subagents_wrote_looks_at_that_one_only() {
        use std::io::Write;
        let claude = tempfile::tempdir().unwrap();
        let cwd = r"C:\work\App";
        let dir = claude.path().join("projects").join(folder::encode(cwd));
        let subs = dir.join("c").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        let call = |id: &str, agent: Option<&str>| {
            let side = agent.map_or(String::new(), |a| format!(r#","isSidechain":true,"agentId":"{a}""#));
            format!("{{\"type\":\"assistant\",\"sessionId\":\"c\"{side},\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"Read\",\"input\":{{\"file_path\":\"C:\\\\w\\\\{id}.ts\"}}}}]}}}}\n")
        };
        let meta = |a: &str| format!(r#"{{"agentType":"general-purpose","description":"Job {a}","toolUseId":"toolu_{a}","spawnDepth":1}}"#);
        std::fs::write(dir.join("c.jsonl"), call("l0", None)).unwrap();
        let ids: Vec<String> = (0..40).map(|k| format!("a{k:02}")).collect();
        for a in &ids {
            std::fs::write(subs.join(format!("agent-{a}.meta.json")), meta(a)).unwrap();
            std::fs::write(subs.join(format!("agent-{a}.jsonl")), call(&format!("{a}-0"), Some(a))).unwrap();
        }
        let mut r = Reader::new(claude.path(), "c", Some(cwd.into()), None);
        r.refresh_hinted(hint::ALL, &HashSet::new());
        assert_eq!(r.spy.state().children.len(), 40);
        let tools = |r: &Reader, a: &str| r.spy.state().children.iter().find(|c| c.id == a).map(|c| c.tools);
        let before = tools(&r, "a07");
        let (looks, reads) = (r.child_looks(), r.reads());
        std::fs::OpenOptions::new().append(true).open(subs.join("agent-a07.jsonl")).unwrap().write_all(call("a07-1", Some("a07")).as_bytes()).unwrap();
        let named: HashSet<String> = ["a07".to_owned()].into();
        r.refresh_hinted(hint::CHILD, &named);
        assert_eq!(tools(&r, "a07"), before.map(|n| n + 1), "the named child's call is read");
        assert_eq!((r.child_looks() - looks, r.reads() - reads), (1, 1), "one look and one read for the one child that changed, not a listing and 40 stats");
        // Named again, unchanged: one look, no read.
        r.refresh_hinted(hint::CHILD, &named);
        assert_eq!((r.child_looks() - looks, r.reads() - reads), (2, 1));
        // A new child's meta file: the folder listed once, the new child read, the 40 others not statted.
        std::fs::write(subs.join("agent-b00.meta.json"), meta("b00")).unwrap();
        std::fs::write(subs.join("agent-b00.jsonl"), call("b00-0", Some("b00"))).unwrap();
        let (looks, reads) = (r.child_looks(), r.reads());
        r.refresh_hinted(hint::META, &HashSet::new());
        assert_eq!(r.spy.state().children.len(), 41);
        assert_eq!(r.child_looks() - looks, 2, "a listing and the new child's look");
        assert_eq!(r.reads() - reads, 2, "its meta file and its transcript");
        // A notice that names nothing (a first read, an overflow): every child looked at, none read again.
        let (looks, reads) = (r.child_looks(), r.reads());
        r.refresh_hinted(hint::ALL, &HashSet::new());
        assert_eq!((r.child_looks() - looks, r.reads() - reads), (42, 0));
    }

    /// A1: a child's transcript that changed is looked at and read in one open, as the lead's is (it
    /// was a stat, itself a file open on Windows, then the read's own open); one that did not
    /// change, one look; one gone, nothing read.
    #[test]
    fn a_changed_childs_transcript_is_looked_at_and_read_in_one_open() {
        use std::io::Write;
        let claude = tempfile::tempdir().unwrap();
        let cwd = r"C:\work\App";
        let dir = claude.path().join("projects").join(folder::encode(cwd));
        let subs = dir.join("c").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        let call = |id: &str, agent: Option<&str>| {
            let side = agent.map_or(String::new(), |a| format!(r#","isSidechain":true,"agentId":"{a}""#));
            format!("{{\"type\":\"assistant\",\"sessionId\":\"c\"{side},\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"Read\",\"input\":{{\"file_path\":\"C:\\\\w\\\\{id}.ts\"}}}}]}}}}\n")
        };
        std::fs::write(dir.join("c.jsonl"), call("l0", None)).unwrap();
        std::fs::write(subs.join("agent-a1.meta.json"), r#"{"description":"Job","toolUseId":"toolu_a1","spawnDepth":1}"#).unwrap();
        let child = subs.join("agent-a1.jsonl");
        std::fs::write(&child, call("a1-0", Some("a1"))).unwrap();
        let mut r = Reader::new(claude.path(), "c", Some(cwd.into()), None);
        r.refresh_hinted(hint::ALL, &HashSet::new());
        let tools = |r: &Reader| r.spy.state().children[0].tools;
        assert_eq!(tools(&r), 1);
        let named: HashSet<String> = ["a1".to_owned()].into();
        let (opens, reads) = (r.child_opens(), r.reads());
        std::fs::OpenOptions::new().append(true).open(&child).unwrap().write_all(call("a1-1", Some("a1")).as_bytes()).unwrap();
        r.refresh_hinted(hint::CHILD, &named);
        assert_eq!(tools(&r), 2, "its new call is read");
        assert_eq!((r.child_opens() - opens, r.reads() - reads), (1, 1), "one open for the look and the read");
        r.refresh_hinted(hint::CHILD, &named);
        assert_eq!((r.child_opens() - opens, r.reads() - reads), (2, 1), "unchanged: one look, no read");
        let written = r.spy.state().children[0].started_at;
        std::fs::remove_file(&child).unwrap();
        r.refresh_hinted(hint::CHILD, &named);
        assert_eq!(r.reads() - reads, 1, "gone: nothing read");
        assert_eq!((tools(&r), r.spy.state().children[0].started_at), (2, written), "and nothing forgotten");
    }

    /// SM1 and A1, in the watch's own passes: once a lead with 40 children is read, a call of one of
    /// them builds that child's row again, never the whole state, and the shared folder watch is
    /// not looked at again (it was at every pass). Its records carry their times, as Claude's and
    /// `kaava-loadgen`'s do (a child with no time to start from moves with each write).
    #[test]
    fn the_watchs_passes_build_the_changed_childs_row_and_leave_its_folder_watch_be() {
        use std::{io::Write, sync::mpsc};
        let claude = tempfile::tempdir().unwrap();
        let cwd = r"C:\work\App";
        let dir = claude.path().join("projects").join(folder::encode(cwd));
        let subs = dir.join("c").join("subagents");
        std::fs::create_dir_all(&subs).unwrap();
        let call = |id: &str, agent: Option<&str>| {
            let side = agent.map_or(String::new(), |a| format!(r#","isSidechain":true,"agentId":"{a}""#));
            format!("{{\"type\":\"assistant\",\"sessionId\":\"c\"{side},\"timestamp\":\"2026-11-26T01:00:00.000Z\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"Read\",\"input\":{{\"file_path\":\"C:\\\\w\\\\{id}.ts\"}}}}]}}}}\n")
        };
        std::fs::write(dir.join("c.jsonl"), call("l0", None)).unwrap();
        for k in 0..40 {
            let a = format!("a{k:02}");
            std::fs::write(subs.join(format!("agent-{a}.meta.json")), format!(r#"{{"description":"Job {a}","toolUseId":"toolu_{a}","spawnDepth":1}}"#)).unwrap();
            std::fs::write(subs.join(format!("agent-{a}.jsonl")), call(&format!("{a}-0"), Some(&a))).unwrap();
        }
        let (tx, rx) = mpsc::channel::<SpyState>();
        let tx = Mutex::new(tx);
        let w = SpyWatch::new(Box::new(move |_, s| {
            let _ = tx.lock().unwrap().send(s);
        }));
        w.follow(1, claude.path(), "c", Some(cwd.into()), None);
        let tools_of = |s: &SpyState| s.children.iter().find(|c| c.id == "a07").map(|c| c.tools);
        let until = |pred: &dyn Fn(&SpyState) -> bool| {
            let end = Instant::now() + Duration::from_secs(15);
            while let Some(left) = end.checked_duration_since(Instant::now()) {
                if rx.recv_timeout(left).is_ok_and(|s| pred(&s)) {
                    return true;
                }
            }
            false
        };
        assert!(until(&|s| s.children.len() == 40), "the 40 children");
        // The watch armed, and its read once more after arming, are done.
        let settle = Instant::now() + Duration::from_secs(10);
        while w.watches() == 0 || w.read_through(&[1])[0].is_some() {
            assert!(Instant::now() < settle, "the folder watch is armed and caught up");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        let ((rows, whole), trees) = (w.built(), w.tree_passes());
        std::fs::OpenOptions::new().append(true).open(subs.join("agent-a07.jsonl")).unwrap().write_all(call("a07-1", Some("a07")).as_bytes()).unwrap();
        assert!(until(&|s| tools_of(s) == Some(2)), "a07's call goes out");
        let (rows2, whole2) = w.built();
        assert_eq!((rows2 - rows, whole2 - whole), (1, 0), "a07's row only, the state not built whole");
        assert_eq!(w.tree_passes(), trees, "the folder watch not looked at again");
        w.stop();
    }

    /// SM1: a pass's states go to a batched listener as one `spies` (one state alone as its `spy`),
    /// and to any other as a `spy` each, the known ones on listening too.
    #[test]
    fn a_batched_listener_gets_a_passs_states_in_one_message() {
        let hub = SpyHub::new();
        let types = |b: &Backlog| -> Vec<String> { b.write(usize::MAX).into_iter().filter_map(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).map(|v| v["type"].as_str().unwrap_or("").to_owned()).collect() };
        let (plain, batched) = (Arc::new(Backlog::new(1 << 20, 1)), Arc::new(Backlog::new(1 << 20, 1)));
        hub.listen(&plain);
        hub.listen_as(&batched, true);
        hub.publish(vec![(1, Arc::new(state(&[("a", ChildState::Working, 1)]))), (2, Arc::default()), (3, Arc::default())]);
        assert_eq!(types(&plain), ["spy", "spy", "spy"]);
        assert_eq!(types(&batched), ["spies"]);
        hub.publish(vec![(2, Arc::new(state(&[("b", ChildState::Working, 1)])))]);
        assert_eq!((types(&plain), types(&batched)), (vec!["spy".to_owned()], vec!["spy".to_owned()]), "one state alone: its own spy");
        let late = Arc::new(Backlog::new(1 << 20, 1));
        hub.listen_as(&late, true);
        let known = late.write(usize::MAX);
        assert_eq!(known.len(), 1);
        let v: serde_json::Value = serde_json::from_str(&known[0]).unwrap();
        assert_eq!(v["spies"].as_array().map(Vec::len), Some(3), "the known states, in one message: {v}");
    }

    #[test]
    fn a_filetime_is_unix_ms() {
        assert_eq!(filetime_ms(116_444_736_000_000_000), Some(0));
        assert_eq!(filetime_ms(134_400_535_615_276_130), Some(1_795_579_961_527));
        assert_eq!(filetime_ms(1), None);
    }

    #[test]
    fn a_read_comes_after_the_debounce_and_its_pace() {
        let mut t = Tracked::new(Reader::new(Path::new("C:\\none"), "c", None, None));
        (t.due, t.hint) = (None, 0);
        let now = Instant::now();
        assert!(mark(&mut t, now, hint::LEAD));
        assert_eq!(t.due, Some(now + DEBOUNCE));
        assert!(!mark(&mut t, now + Duration::from_millis(50), hint::LEAD), "a second notification wakes nothing");
        assert_eq!(t.due, Some(now + DEBOUNCE), "and does not push it back");
        // After a read: a lead's change no sooner than 250 ms after it; a child's only, 1 s.
        (t.due, t.hint, t.last_read) = (None, 0, Some(now));
        mark(&mut t, now + Duration::from_millis(10), hint::CHILD);
        assert_eq!(t.due, Some(now + MINOR_EVERY), "a child's calls: once every MINOR_EVERY");
        assert!(mark(&mut t, now + Duration::from_millis(20), hint::META), "a meta file brings it forward");
        assert_eq!(t.due, Some(now + COALESCE));
    }

    /// How far the Spy has read, for the radar: behind from a notice until the read that follows
    /// it is handed over (its records told to the hooks), not merely done; then caught up. A tab
    /// with nothing watched is never caught up (no notice can come for it).
    #[test]
    fn a_read_counts_once_it_is_handed_over() {
        let mut st = State::default();
        let mut t = Tracked::new(Reader::new(Path::new("C:\\none"), "c", None, None));
        assert_eq!(t.read_through(), Some(0), "a new tab: behind, nothing read");
        (t.due, t.noticed, t.tree) = (None, None, Some(PathBuf::from("C:\\none")));
        assert_eq!(t.read_through(), None, "watched, nothing noticed: caught up");
        let now = Instant::now();
        mark(&mut t, now, hint::CHILD);
        assert_eq!(t.read_through(), Some(0), "a notice not read yet");
        // The run loop's read: due and noticed taken, the read's start kept until its hand-over.
        (t.due, t.noticed, t.reading_ms) = (None, None, Some(5_000));
        assert_eq!(t.read_through(), Some(0), "read but not handed over: its calls aren't the radar's yet");
        st.tracked.insert(2, t);
        handed_over(&mut st, &[2]);
        assert_eq!(st.tracked[&2].read_through(), None);
        assert_eq!(st.tracked[&2].read_ms, 5_000);
        mark(st.tracked.get_mut(&2).unwrap(), now, hint::LEAD);
        assert_eq!(st.tracked[&2].read_through(), Some(5_000), "behind again: read through its last read's start");
        st.tracked.get_mut(&2).unwrap().tree = None;
        (st.tracked.get_mut(&2).unwrap().due, st.tracked.get_mut(&2).unwrap().noticed) = (None, None);
        assert_eq!(st.tracked[&2].read_through(), Some(5_000), "nothing watched: never caught up");
    }

    /// The folder watch's filter: a tracked conversation's lead, meta files and subagent
    /// transcripts, each its hint; anything else dropped before it wakes anything.
    #[test]
    fn the_filter_keeps_only_tracked_conversations_files() {
        let convs = vec!["c1".to_owned(), "c2".to_owned()];
        assert_eq!(classify("c1.jsonl", &convs), Some((0, hint::LEAD)));
        assert_eq!(classify("c2\\subagents\\agent-a1.meta.json", &convs), Some((1, hint::META)));
        assert_eq!(classify("c2\\subagents\\agent-a1.jsonl", &convs), Some((1, hint::CHILD)));
        assert_eq!(child_named("c2\\subagents\\agent-a1.jsonl"), Some("a1"), "the child it names (SM1: only it is read)");
        assert_eq!(child_named("c2\\subagents\\agent-a1.meta.json"), None);
        assert_eq!(classify("c2\\subagents", &convs), Some((1, hint::META)));
        assert_eq!(classify("c1", &convs), Some((0, hint::LEAD | hint::META)), "the folder itself: a move");
        for drop in ["agent-1a2b3c4.jsonl", "ff2a0f5f-7243-4497-aea1-9e06b7773326.jsonl", "c3.jsonl", "c1\\subagents\\agent-a1.meta.json.tmp", "c1\\tool-results\\toolu_1.txt", "c1\\subagents\\x\\y", "memory\\notes.md", "c1.jsonl.tmp"] {
            assert_eq!(classify(drop, &convs), None, "{drop}");
        }
    }

    fn state(children: &[(&str, ChildState, u32)]) -> SpyState {
        SpyState {
            children: children
                .iter()
                .map(|(id, st, tools)| kaava_ipc::Child { id: (*id).into(), kind: kaava_ipc::ChildKind::Subagent, name: format!("Job {id}"), agent_type: None, model: None, effort: None, goal: None, state: *st, started_at: 1, finished_at: None, tools: *tools, last_tool: None, depth: 1, parent: None, branch: None, has_result: false, tokens: None, files_n: None })
                .collect(),
            ..SpyState::default()
        }
    }

    /// What is sent at once, and what waits a second.
    #[test]
    fn a_state_change_is_significant_and_a_count_is_not() {
        let base = state(&[("a", ChildState::Working, 3)]);
        assert!(!significant(&base, &state(&[("a", ChildState::Working, 4)])), "a tool count");
        let mut call = base.clone();
        call.children[0].last_tool = Some(ToolNow { name: "Read".into(), target: Some("x".into()), since: 1, waiting: None });
        call.lead.tools = 9;
        call.lead.tool = Some(ToolNow { name: "Bash".into(), target: Some("ls".into()), since: 1, waiting: None });
        assert!(!significant(&base, &call), "calls");
        assert!(significant(&base, &state(&[("a", ChildState::Done, 3)])), "a state");
        assert!(significant(&base, &state(&[("a", ChildState::Working, 3), ("b", ChildState::Working, 0)])), "a new child");
        let mut folded = base.clone();
        folded.folded.done = 1;
        assert!(significant(&base, &folded));
        let mut waits = call.clone();
        waits.lead.tool.as_mut().unwrap().waiting = Some("permission prompt".into());
        assert!(significant(&call, &waits), "what it waits for");
        let mut plan = base.clone();
        plan.plan = Some(kaava_ipc::PlanCount { done: 1, total: 3 });
        assert!(significant(&base, &plan));
        // The permission mode (the controller plan, M2.9): shown at once.
        let mut mode = base.clone();
        mode.lead.permission_mode = Some(kaava_ipc::PermissionMode::Plan);
        assert!(significant(&base, &mode), "the permission mode");
        let mut model = base.clone();
        model.lead.model = Some("model-a".into());
        assert!(significant(&base, &model), "the model");
        let mut effort = model.clone();
        effort.lead.effort = Some("low".into());
        assert!(significant(&model, &effort), "the effort");
    }
}