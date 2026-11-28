//! The collision model (the radar plan, §2.2), pure: the touch index, the sessions' facts and the
//! dismissals in, the collisions out. No file, thread or clock (the time is given), so the whole
//! matrix (M1-M15) runs as tests.
//!
//! - **Both edited (L1, CR1):** two sessions' agents (leads or subagents) edited one file in one
//!   folder, and it has not been clean since (the index drops what a clean status saw: CR2). One
//!   collision per pair of sessions and folder, however many files.
//! - **Changed under it (L2):** a file a session edited changed on disk, explained by no edit call,
//!   while another session was working in that folder (the index's disk note, Task 3).
//! - **Merge overlap (L3):** the same repository-relative path edited in two worktrees of one
//!   repository, by two sessions. Never a banner: a risk on both review cards.
//! - **Within one lead (CR3):** two subagents of one session edited one file, and no other session
//!   did. A note on that session, never a banner.
//! - **Edited outside (CR8):** a session isolated in its own worktree edited a file in another
//!   worktree of its repository (the shared copy) after it was isolated.
//!
//! A session that ended over [`ENDED_GRACE`] ago can no longer write: its pairs are hidden
//! (`ended`). A pair whose only shared edits by an isolated session came before its isolation is
//! hidden (`isolated`). A dismissed collision stays hidden until either side edits one of its files
//! again ([`Inputs::dismissed`]: the latest edit time it was dismissed at).

use std::collections::{BTreeMap, HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};

use kaava_ipc::SessionId;

use super::{
    index::{LEAD, Touch, TouchIndex},
    path_key::fold,
};

/// An ended session's edits count this long after its end (M9b), not after (M9).
pub const ENDED_GRACE: u64 = 10 * 60 * 1000;
/// The most files listed in one collision; the rest are counted (`more`).
pub const FILES_MAX: usize = 20;
/// The most collisions shown at once (64 sessions on one file would be 2 016 pairs).
pub const COLLISIONS_MAX: usize = 128;

/// A collision's evidence (CR1, CR3, CR8), strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    BothEdited,
    EditedOutside,
    ChangedUnder,
    WithinLead,
    MergeOverlap,
}

impl Level {
    /// Its name on the wire (and in ids).
    pub fn name(self) -> &'static str {
        match self {
            Level::BothEdited => "both_edited",
            Level::EditedOutside => "edited_outside",
            Level::ChangedUnder => "changed_under",
            Level::WithinLead => "within_lead",
            Level::MergeOverlap => "merge_overlap",
        }
    }

    /// Whether it is a banner in the terminal (L1, L2, CR8), not a note or a review risk.
    pub fn banner(self) -> bool {
        matches!(self, Level::BothEdited | Level::ChangedUnder | Level::EditedOutside)
    }
}

/// What a session is doing, as its pid file says (busy, idle, waiting) or its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Working,
    Idle,
    NeedsYou,
    /// Ended at (Unix ms).
    Ended(u64),
}

/// What the model knows of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub activity: Activity,
    /// The worktree its folder is in (an index of the index's roots), when known.
    pub root: Option<usize>,
    /// Isolated in its own worktree (`root`: `claude --worktree`, or moved there) since then (Unix
    /// ms).
    pub isolated_since: Option<u64>,
    /// Its own worktree's folder, absolute and folded (`claude --worktree`'s, or the one a Resume
    /// started in): an edit inside it is its own copy's, never CR8's "outside", whatever root the
    /// index found for it or for its cwd (the Chief of Staff's E2E run 2).
    pub own_dir: Option<String>,
}

impl Default for Facts {
    fn default() -> Self {
        Self { activity: Activity::Idle, root: None, isolated_since: None, own_dir: None }
    }
}

/// Whether the folded path `path` is folder `dir` (folded) or inside it.
fn within(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// The model's inputs.
pub struct Inputs<'a> {
    pub index: &'a TouchIndex,
    pub sessions: &'a HashMap<SessionId, Facts>,
    /// Dismissed collisions: the latest edit time of each when it was dismissed.
    pub dismissed: &'a HashMap<String, u64>,
    pub now: u64,
}

/// One agent's edits in a collision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct By {
    pub session: SessionId,
    /// The subagent's id (the Spy's), `None` for the lead.
    pub child: Option<String>,
    /// Its last edit of the file (for L2's suspect: the disk change).
    pub at: u64,
}

/// A file in a collision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Its full path, as spelled.
    pub path: String,
    pub by: Vec<By>,
}

/// A collision (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collision {
    /// Stable for the same level and sessions (and, for a merge overlap, worktree): the same after a
    /// restart (M14), and when a worktree's root is learned after its files.
    pub id: String,
    pub level: Level,
    /// The sessions, lowest id first (one for within-lead and edited-outside).
    pub sessions: Vec<SessionId>,
    /// The worktree's root (the file's folder when outside every worktree: "").
    pub worktree: String,
    /// For a merge overlap: the other worktree's root.
    pub other_worktree: Option<String>,
    /// The latest edited first, [`FILES_MAX`] at most.
    pub files: Vec<File>,
    /// Files past those.
    pub more: u32,
    /// When it began (the second side's first edit of a file, the earliest such).
    pub since: u64,
    /// Every file is listed as changed by the last status of its worktree.
    pub dirty: bool,
    /// The latest edit (or disk change) in it: a dismissal holds until something is newer.
    pub latest: u64,
}

/// Why a collision is not shown (any more).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hidden {
    Ended,
    Isolated,
    Dismissed,
}

/// The model's outputs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// By level, then since.
    pub shown: Vec<Collision>,
    /// Collisions there are, but not shown, and why.
    pub hidden: Vec<(String, Hidden)>,
}

/// A group being built: its files (index keys) with each one's agents, and its ends.
#[derive(Default)]
struct Group {
    files: Vec<(u64, Vec<By>, u64)>, // key, by, since
    /// Its files' worktree (the lowest index, when they are in several).
    root: Option<usize>,
    other_root: Option<usize>,
    /// Whether any file of it is live (no expired or pre-isolation side).
    live: bool,
    ended: bool,
}

/// The key of a group: level, the worktree (L3's only: a pair's other collisions hold whatever the
/// folder, so a root learned later never changes an id), sessions.
type GroupKey = (Level, Option<usize>, SessionId, SessionId);

fn hash_of(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// The collisions (see the module docs).
pub fn collisions(inp: &Inputs) -> Outcome {
    let ix = inp.index;
    let facts = |s: SessionId| inp.sessions.get(&s).cloned().unwrap_or_default();
    let expired = |s: SessionId| matches!(facts(s).activity, Activity::Ended(at) if inp.now.saturating_sub(at) > ENDED_GRACE);
    // A touch that came before its session's isolation, in a worktree not its own.
    let pre_isolation = |t: &Touch, root: Option<usize>| {
        let f = facts(t.session);
        f.isolated_since.is_some_and(|since| t.last_at < since) && root != f.root
    };
    let by = |t: &Touch| By { session: t.session, child: ix.child_name(t.child).map(str::to_owned), at: t.last_at };
    let mut groups: BTreeMap<GroupKey, Group> = BTreeMap::new();
    let mut add = |key: GroupKey, file: u64, agents: Vec<By>, since: u64, live: bool, ended: bool, other: Option<usize>| {
        let (level, root, a, b) = key;
        let g = groups.entry(if level == Level::MergeOverlap { key } else { (level, None, a, b) }).or_default();
        g.root = match (g.root, root) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        };
        g.files.push((file, agents, since));
        g.live |= live;
        g.ended |= ended;
        if other.is_some() {
            g.other_root = other;
        }
    };
    // L3's sides: each repository-relative path's touches, per worktree.
    let mut by_rel: HashMap<(String, String), Vec<(usize, u64)>> = HashMap::new();

    for (key, e) in ix.entries() {
        let sessions = sorted_sessions(e.touches);
        // L1: each pair of sessions on the file.
        for (i, &a) in sessions.iter().enumerate() {
            for &b in &sessions[i + 1..] {
                let side = |s: SessionId| e.touches.iter().filter(move |t| t.session == s);
                let ended = expired(a) || expired(b);
                let isolated = side(a).all(|t| pre_isolation(t, e.root())) || side(b).all(|t| pre_isolation(t, e.root()));
                let since = side(a).map(|t| t.first_at).min().unwrap_or(0).max(side(b).map(|t| t.first_at).min().unwrap_or(0));
                let agents = side(a).chain(side(b)).map(by).collect();
                add((Level::BothEdited, e.root(), a, b), key, agents, since, !ended && !isolated, ended, None);
            }
        }
        // Within one lead: one session, two of its subagents.
        if let [s] = sessions[..] {
            let kids: Vec<&Touch> = e.touches.iter().filter(|t| t.child != LEAD).collect();
            if kids.len() >= 2 {
                let mut firsts: Vec<u64> = kids.iter().map(|t| t.first_at).collect();
                firsts.sort_unstable();
                add((Level::WithinLead, e.root(), s, s), key, kids.iter().map(|t| by(t)).collect(), firsts[1], !expired(s), expired(s), None);
            }
        }
        // L2: a disk change while another session worked there.
        if let Some(d) = &e.disk {
            for &t in &sessions {
                for &s in d.suspects.iter().filter(|s| !sessions.contains(s)) {
                    let (a, b) = (t.min(s), t.max(s));
                    let mut agents: Vec<By> = e.touches.iter().filter(|x| x.session == t).map(by).collect();
                    agents.push(By { session: s, child: None, at: d.at });
                    let ended = expired(t) || expired(s);
                    add((Level::ChangedUnder, e.root(), a, b), key, agents, d.at, !ended, ended, None);
                }
            }
        }
        // CR8: an isolated session's edits outside its own worktree, after it was isolated.
        for t in e.touches {
            let f = facts(t.session);
            let (Some(since), Some(own)) = (f.isolated_since, f.root) else { continue };
            let same_repo = e.root().and_then(|r| ix.roots().get(r)).zip(ix.roots().get(own)).is_some_and(|(x, y)| x.repo == y.repo);
            let its_own = f.own_dir.as_deref().is_some_and(|d| within(&fold(&ix.full_path(e)), d));
            if t.last_at >= since && e.root() != Some(own) && same_repo && !its_own {
                add((Level::EditedOutside, e.root(), t.session, t.session), key, vec![by(t)], t.first_at.max(since), !expired(t.session), expired(t.session), None);
            }
        }
        if let Some(r) = e.root().and_then(|r| ix.roots().get(r).map(|x| (r, x))) {
            by_rel.entry((r.1.repo.clone(), fold(e.path()))).or_default().push((r.0, key));
        }
    }
    // L3: the same path in two worktrees of one repository, by two sessions.
    for sides in by_rel.values().filter(|v| v.len() >= 2) {
        for (i, &(ra, ka)) in sides.iter().enumerate() {
            for &(rb, kb) in &sides[i + 1..] {
                let (Some(ea), Some(eb)) = (ix.entry_by_id(ka), ix.entry_by_id(kb)) else { continue };
                for ta in ea.touches {
                    for tb in eb.touches.iter().filter(|tb| tb.session != ta.session) {
                        // The lower session first: its worktree and its copy of the file are the
                        // collision's, the other's worktree its `other_worktree`.
                        let (lo, hi) = if ta.session < tb.session { ((ta, ra, ka), (tb, rb)) } else { ((tb, rb, kb), (ta, ra)) };
                        add((Level::MergeOverlap, Some(lo.1), lo.0.session, hi.0.session), lo.2, vec![by(lo.0), by(hi.0)], lo.0.first_at.max(hi.0.first_at), true, false, Some(hi.1));
                    }
                }
            }
        }
    }

    let mut out = Outcome::default();
    for ((level, root, a, b), g) in groups {
        let scope = g.root.and_then(|r| ix.roots().get(r));
        let id = match root.and_then(|r| ix.roots().get(r)) {
            Some(r) => format!("{}-{a}-{b}-{:016x}", level.name(), hash_of(&r.folded)),
            None => format!("{}-{a}-{b}", level.name()),
        };
        if !g.live {
            out.hidden.push((id, if g.ended { Hidden::Ended } else { Hidden::Isolated }));
            continue;
        }
        // One file's agents, merged (a pair of subagents may each be listed once per file).
        let mut files: Vec<(u64, Vec<By>, u64)> = Vec::new();
        for (k, agents, since) in g.files {
            match files.iter_mut().find(|f| f.0 == k) {
                Some(f) => {
                    for x in agents {
                        if !f.1.contains(&x) {
                            f.1.push(x);
                        }
                    }
                    f.2 = f.2.min(since);
                }
                None => files.push((k, agents, since)),
            }
        }
        let latest_of = |f: &(u64, Vec<By>, u64)| f.1.iter().map(|x| x.at).max().unwrap_or(0);
        files.sort_by(|x, y| latest_of(y).cmp(&latest_of(x)).then(x.0.cmp(&y.0)));
        let latest = files.iter().map(latest_of).max().unwrap_or(0);
        let since = files.iter().map(|f| f.2).min().unwrap_or(0);
        let dirty = files.iter().all(|f| ix.entry_by_id(f.0).is_some_and(|e| ix.dirty(e) == Some(true)));
        if inp.dismissed.get(&id).is_some_and(|&at| latest <= at) {
            out.hidden.push((id, Hidden::Dismissed));
            continue;
        }
        let more = files.len().saturating_sub(FILES_MAX) as u32;
        let files = files
            .into_iter()
            .take(FILES_MAX)
            .filter_map(|(k, mut agents, _)| {
                agents.sort_by(|x, y| (x.session, &x.child).cmp(&(y.session, &y.child)));
                ix.entry_by_id(k).map(|e| File { path: ix.full_path(e), by: agents })
            })
            .collect();
        let sessions = if a == b { vec![a] } else { vec![a, b] };
        let worktree = scope.map_or_else(String::new, |r| r.shown.clone());
        let other_worktree = g.other_root.and_then(|r| ix.roots().get(r)).map(|r| r.shown.clone());
        out.shown.push(Collision { id, level, sessions, worktree, other_worktree, files, more, since, dirty, latest });
    }
    out.shown.sort_by(|x, y| (x.level, x.since, &x.id).cmp(&(y.level, y.since, &y.id)));
    out.shown.truncate(COLLISIONS_MAX);
    out.hidden.sort();
    out
}

/// The distinct sessions among `touches`, in order.
fn sorted_sessions(touches: &[Touch]) -> Vec<SessionId> {
    let mut v: Vec<SessionId> = touches.iter().map(|t| t.session).collect();
    v.sort_unstable();
    v.dedup();
    v
}
