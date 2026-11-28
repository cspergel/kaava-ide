//! Disk changes against the index (the radar plan, Task 3; L2), pure: the repo watcher's change
//! notices for files the index holds, checked against the edit calls that could explain them.
//!
//! - **One hash lookup a path** ([`Disk::changed`]): a changed path is folded and looked up in the
//!   index ([`TouchIndex::lookup`]); a path not there costs nothing more. Paths the repo watcher's
//!   filter drops (`target\`, `node_modules\`, ignored folders, the git folder) never reach it.
//! - **Judged once the Spy has read past it** ([`Disk::settle`]): no sooner than [`SETTLE`] after
//!   the change, and only when the Spy has handed over every record that the sessions it waits on
//!   (those working in the worktree when it changed, and the file's touchers) wrote up to
//!   [`WINDOW`] after it. So a session's own write whose edit call the Spy reads late is never
//!   judged before that call is known. A Spy that doesn't read a session's transcript (it stopped,
//!   or the read is slow) holds the judgement [`BOUND`] at most. Nothing is polled: a held change
//!   is looked at again when the Spy reads ([`Disk::waiting`]) or at its bound.
//! - **Explained, or not:** a change is an edit call's if any session's call for the file is still
//!   waiting for its result, or its last call or result is within [`WINDOW`] of the change.
//!   Otherwise, if a session other than the file's touchers was working in that worktree
//!   when it changed, it is an L2 candidate: the file's disk note, those sessions its suspects. If
//!   no one else was working (the toucher's own command, a formatter, the user alone), nothing.
//! - A burst of notices for one save is one change.

use std::collections::HashMap;

use kaava_ipc::SessionId;

use super::{
    index::{DiskChange, TouchIndex},
    model::{Activity, Facts},
    path_key::fold,
};

/// An edit call explains a change this close to its call or its result (ms).
pub const WINDOW: u64 = 2_000;
/// A change is judged no sooner than this after it (ms): the window, and the notices' delivery.
/// The Spy's own read delay is waited for as it is, not guessed ([`Disk::settle`]).
pub const SETTLE: u64 = WINDOW + 100;
/// A change is judged by this long after it (ms) whatever the Spy has read: a transcript no longer
/// read can't hold it (a late call still takes its note back: [`Disk::explained_late`]).
pub const BOUND: u64 = 5_000;
/// The most changes awaiting judgement (a storm of saves to touched files can't grow it).
pub const PENDING_MAX: usize = 1024;

/// How far the Spy has read a session's records: `None`, all it was told of; `Some(t)`, every one
/// written before `t` (Unix ms), and more may wait (`SpyWatch::read_through`).
pub type ReadThrough<'a> = &'a dyn Fn(SessionId) -> Option<u64>;

/// `KAAVA_RADAR_TRACE` set: each L2 candidate (its file, the touches' times and how far the Spy
/// had read, relative to the change) and each late call of a noted file goes to stderr, to tell a
/// late change notice from a late read. Read once; nothing otherwise.
fn tracing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KAAVA_RADAR_TRACE").is_some())
}

/// A change of a touched file, awaiting judgement.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    file: u64,
    at: u64,
    /// The sessions working in the file's worktree when it changed.
    working: Vec<SessionId>,
    /// Due, but held for the Spy: looked at again when it reads, or at [`BOUND`].
    held: bool,
}

/// The changes awaiting judgement (see the module docs).
#[derive(Debug, Default)]
pub struct Disk {
    pending: Vec<Pending>,
    /// Changes judged so far, and those that made an L2 candidate (tests' counters).
    pub judged: u64,
    pub candidates: u64,
    /// Changes held for the Spy, and those judged at their bound with it still behind (counters).
    pub held: u64,
    pub bounded: u64,
}

impl Disk {
    pub fn new() -> Self {
        Self::default()
    }

    /// The file at `full` (an absolute path, as the watcher names it) changed at `now` (Unix ms).
    /// `sessions`: who works where now. Whether it is a touched file (a judgement is then due at
    /// [`Self::next`]).
    pub fn changed(&mut self, ix: &mut TouchIndex, full: &str, now: u64, sessions: &HashMap<SessionId, Facts>) -> bool {
        let Some(file) = ix.lookup(&fold(full)) else { return false };
        if self.pending.iter().any(|p| p.file == file && now.saturating_sub(p.at) <= WINDOW) {
            return true; // the same save, notified again
        }
        let root = ix.entry_by_id(file).and_then(|e| e.root);
        let mut working: Vec<SessionId> = sessions.iter().filter(|(_, f)| f.activity == Activity::Working && f.root.is_some() && f.root == root.map(|r| r as usize)).map(|(s, _)| *s).collect();
        working.sort_unstable();
        if self.pending.len() >= PENDING_MAX {
            self.pending.remove(0);
        }
        self.pending.push(Pending { file, at: now, working, held: false });
        true
    }

    /// When the next judgement is due (Unix ms), if any is: a held change's at its bound (the Spy's
    /// reads bring it sooner), so nothing is polled while it waits.
    pub fn next(&self) -> Option<u64> {
        self.pending.iter().map(|p| p.at + if p.held { BOUND } else { SETTLE }).min()
    }

    /// Whether a change is held for the Spy (its reads are to bring [`Self::settle`] again).
    pub fn waiting(&self) -> bool {
        self.pending.iter().any(|p| p.held)
    }

    /// The sessions whose reads the changes due by `now` wait on: the ones working in the file's
    /// worktree when it changed, and the file's touchers. Sorted, each once.
    pub fn awaited(&self, ix: &TouchIndex, now: u64) -> Vec<SessionId> {
        let mut out: Vec<SessionId> = Vec::new();
        for p in self.pending.iter().filter(|p| p.at + SETTLE <= now) {
            out.extend(&p.working);
            if let Some(e) = ix.entry_by_id(p.file) {
                out.extend(e.touches.iter().map(|t| t.session));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Judges every change due by `now` that the Spy has read past (`read`; see the module docs),
    /// and every one at its bound; the rest are held. Whether any made a disk note.
    pub fn settle(&mut self, ix: &mut TouchIndex, now: u64, read: ReadThrough<'_>) -> bool {
        let (due, rest): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut self.pending).into_iter().partition(|p| p.at + SETTLE <= now);
        self.pending = rest;
        let mut noted = false;
        for mut p in due {
            let Some(e) = ix.entry_by_id(p.file) else {
                self.judged += 1;
                continue; // clean since: nothing to say
            };
            // The Spy hasn't handed over all that a session it waits on wrote up to the window's end.
            let behind = p.working.iter().copied().chain(e.touches.iter().map(|t| t.session)).any(|s| read(s).is_some_and(|t| t < p.at + WINDOW));
            if behind && now < p.at + BOUND {
                if !p.held {
                    self.held += 1;
                    p.held = true;
                }
                self.pending.push(p);
                continue;
            }
            self.bounded += u64::from(behind);
            self.judged += 1;
            let near = |t: u64| t != 0 && t.abs_diff(p.at) <= WINDOW;
            let explained = e.touches.iter().any(|t| !t.settled() || near(t.last_at) || near(t.done_at) || (t.last_at <= p.at && p.at <= t.done_at));
            if explained {
                continue;
            }
            let suspects: Vec<SessionId> = p.working.iter().copied().filter(|s| !e.touches.iter().any(|t| t.session == *s)).collect();
            if suspects.is_empty() {
                continue; // no one else was working there: its own command, a formatter, the user
            }
            self.candidates += 1;
            noted = true;
            if tracing() {
                let ts: Vec<String> = e.touches.iter().map(|t| format!("s{} c{} last {} done {} open {} first {}", t.session, t.child, t.last_at as i64 - p.at as i64, t.done_at as i64 - p.at as i64, t.open, t.first_at as i64 - p.at as i64)).collect();
                let rs: Vec<String> = p.working.iter().copied().chain(e.touches.iter().map(|t| t.session)).map(|s| format!("s{s}:{:?}", read(s).map(|t| t as i64 - p.at as i64))).collect();
                eprintln!("radar-trace L2 {} at {} judged +{} held {} behind {} working {:?} touches [{}] reads [{}]", e.path(), p.at, now - p.at, p.held, behind, p.working, ts.join("; "), rs.join(" "));
            }
            ix.disk_note(p.file, |d| match d {
                Some(d) => {
                    d.at = p.at;
                    for s in &suspects {
                        if !d.suspects.contains(s) {
                            d.suspects.push(*s);
                        }
                    }
                    d.count = d.count.saturating_add(1);
                }
                None => *d = Some(Box::new(DiskChange { at: p.at, suspects: suspects.clone(), count: 1 })),
            });
        }
        noted
    }

    /// An edit call of file `id` at `at` (its record's time) was read after a change it explains
    /// was judged: the Spy read the transcript more than [`SETTLE`] after the write (a loaded
    /// machine, a big record before it). That change was the session's own write, not L2: its
    /// note is taken back (the latest of its changes; one of several, a count less). Whether a
    /// note changed.
    pub fn explained_late(ix: &mut TouchIndex, id: u64, at: u64) -> bool {
        let Some(d) = ix.entry_by_id(id).and_then(|e| e.disk) else { return false };
        if tracing() {
            eprintln!("radar-trace late call {} call {} note {} diff {}", ix.entry_by_id(id).map(|e| e.path().to_owned()).unwrap_or_default(), at, d.at, at as i64 - d.at as i64);
        }
        if d.at.abs_diff(at) > WINDOW {
            return false;
        }
        ix.disk_note(id, |d| {
            if let Some(x) = d {
                if x.count <= 1 {
                    *d = None;
                } else {
                    x.count -= 1;
                }
            }
        });
        true
    }

    /// Changes awaiting judgement.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::radar::{
        model::{Inputs, Level, collisions},
        path_key::PathKey,
    };

    const REPO: &str = r"C:\Repo";
    const A: &str = r"C:\Repo\src\a.rs";

    fn world() -> (TouchIndex, HashMap<SessionId, Facts>) {
        let mut ix = TouchIndex::new();
        ix.add_root(REPO, r"C:\Repo\.git");
        ix.add_root(r"C:\Repo\.claude\worktrees\kaava-s04", r"C:\Repo\.git");
        let mut f = HashMap::new();
        f.insert(2, Facts { activity: Activity::Working, root: Some(0), isolated_since: None, own_dir: None });
        f.insert(3, Facts { activity: Activity::Working, root: Some(0), isolated_since: None, own_dir: None });
        f.insert(4, Facts { activity: Activity::Working, root: Some(1), isolated_since: None, own_dir: None });
        (ix, f)
    }

    /// S02 edits `a.rs` at 1 000 (its result 100 ms later).
    fn s02_edits(ix: &mut TouchIndex) {
        ix.edit_called(2, None, Some("t1"), &PathKey::new(A, None).unwrap(), 1_000);
        ix.edit_done(2, None, "t1", 1_100, false);
    }

    fn note(ix: &TouchIndex) -> Option<Vec<SessionId>> {
        ix.entry(&PathKey::new(A, None).unwrap()).and_then(|e| e.disk).map(|d| d.suspects.clone())
    }

    /// The edit's own write is explained: within the window of its call or its result.
    #[test]
    fn an_edit_calls_own_change_is_explained() {
        let (mut ix, f) = world();
        s02_edits(&mut ix);
        let mut d = Disk::new();
        assert!(d.changed(&mut ix, A, 1_050, &f));
        assert_eq!(d.next(), Some(1_050 + SETTLE));
        assert!(!d.settle(&mut ix, 1_050 + SETTLE - 1, &|_| None), "not judged before it is due");
        assert_eq!(d.len(), 1);
        assert!(!d.settle(&mut ix, 1_050 + SETTLE, &|_| None));
        assert_eq!((d.judged, d.candidates, d.len()), (1, 0, 0));
        assert_eq!(note(&ix), None);
        // The window's edge: 2 s after the result still the call's; a millisecond past it, not.
        let mut d = Disk::new();
        d.changed(&mut ix, A, 1_100 + WINDOW, &f);
        d.settle(&mut ix, u64::MAX / 2, &|_| None);
        assert_eq!(note(&ix), None);
        d.changed(&mut ix, A, 1_101 + WINDOW, &f);
        d.settle(&mut ix, u64::MAX / 2, &|_| None);
        assert_eq!(note(&ix), Some(vec![3]));
    }

    /// A call still waiting for its result (a permission prompt) explains any change.
    #[test]
    fn a_pending_call_explains_a_change() {
        let (mut ix, f) = world();
        ix.edit_called(2, None, Some("t1"), &PathKey::new(A, None).unwrap(), 1_000);
        let mut d = Disk::new();
        d.changed(&mut ix, A, 90_000, &f);
        d.settle(&mut ix, 100_000, &|_| None);
        assert_eq!(note(&ix), None);
    }

    /// `shell-write` by S03 into S02's file (or the user's editor saving it) while S03 works: an L2
    /// candidate, S03 its suspect, and the model's L2 for the pair.
    #[test]
    fn another_sessions_write_while_it_works_is_l2() {
        let (mut ix, f) = world();
        s02_edits(&mut ix);
        let mut d = Disk::new();
        d.changed(&mut ix, r"c:\repo\SRC\A.rs", 60_000, &f);
        d.changed(&mut ix, A, 60_010, &f);
        assert_eq!(d.len(), 1, "a burst of notices for one save is one change");
        assert!(d.settle(&mut ix, 60_000 + SETTLE, &|_| None));
        assert_eq!(note(&ix), Some(vec![3]), "S04 works in another worktree: no suspect");
        let o = collisions(&Inputs { index: &ix, sessions: &f, dismissed: &HashMap::new(), now: 70_000 });
        assert_eq!(o.shown.iter().map(|c| (c.level, c.sessions.clone())).collect::<Vec<_>>(), [(Level::ChangedUnder, vec![2, 3])]);
        assert_eq!(o.shown[0].files[0].by.iter().map(|b| (b.session, b.at)).collect::<Vec<_>>(), [(2, 1_000), (3, 60_000)]);
        // Again: counted.
        d.changed(&mut ix, A, 90_000, &f);
        d.settle(&mut ix, 100_000, &|_| None);
        assert_eq!(ix.entry(&PathKey::new(A, None).unwrap()).unwrap().disk.as_ref().unwrap().count, 2);
    }

    /// The toucher working alone (its own command, a formatter, the user): nothing.
    #[test]
    fn the_toucher_working_alone_is_no_l2() {
        let (mut ix, mut f) = world();
        s02_edits(&mut ix);
        f.get_mut(&3).unwrap().activity = Activity::Idle;
        let mut d = Disk::new();
        d.changed(&mut ix, A, 60_000, &f);
        d.settle(&mut ix, 70_000, &|_| None);
        assert_eq!(note(&ix), None);
        assert_eq!(d.candidates, 0);
        // S03 has edited the file too: a toucher, never a suspect (that is L1's).
        f.get_mut(&3).unwrap().activity = Activity::Working;
        ix.edit_called(3, None, Some("t2"), &PathKey::new(A, None).unwrap(), 5_000);
        ix.edit_done(3, None, "t2", 5_100, false);
        d.changed(&mut ix, A, 60_000, &f);
        d.settle(&mut ix, 70_000, &|_| None);
        assert_eq!(note(&ix), None);
    }

    /// A path the index doesn't hold costs one lookup and nothing else.
    #[test]
    fn a_path_not_touched_costs_one_lookup() {
        let (mut ix, f) = world();
        s02_edits(&mut ix);
        for i in 0..100 {
            ix.edit_called(5, None, Some("x"), &PathKey::new(&format!(r"C:\Repo\f{i}.rs"), None).unwrap(), 1);
        }
        let before = ix.lookups;
        let mut d = Disk::new();
        assert!(!d.changed(&mut ix, r"C:\Repo\src\untouched.rs", 60_000, &f));
        assert_eq!(ix.lookups - before, 1);
        assert!(d.is_empty() && d.next().is_none());
    }

    /// A file clean since its change: nothing to say.
    #[test]
    fn a_file_clean_before_its_judgement_says_nothing() {
        let (mut ix, f) = world();
        s02_edits(&mut ix);
        let mut d = Disk::new();
        d.changed(&mut ix, A, 60_000, &f);
        ix.status(REPO, r"C:\Repo\.git", 61_000, Some(crate::radar::status::DirtySet::parse("")));
        assert!(!d.settle(&mut ix, 70_000, &|_| None));
        assert!(ix.is_empty());
    }
}
