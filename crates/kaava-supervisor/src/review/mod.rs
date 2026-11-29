//! The review of an agent's work (docs/plans/2026-11-27-review-cards-timeline.md): read-only facts
//! about what a session was asked, what changed, what it ran and what may be wrong, for its card
//! in the rail. Kaava never commits, merges or pushes from here (N16), never runs a git command
//! that writes (every call goes through `git.rs`), and never writes under Claude's folder.
//!
//! - [`marks`]: Approve (a checkpoint) and the review marks (Task 5).
//! - [`assemble`]: the review itself, pure (Task 3); [`sources`]: where its facts come from;
//!   [`review`] puts them together, one at a time, below normal priority, cached.

pub mod assemble;
pub mod marks;
pub mod sources;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Result, anyhow};
use kaava_ipc::{Program, ServerMsg, SessionId};

use crate::{agents::claude as claude_agent, session::SessionManager};

/// What the review knows of a session from the supervisor's memory (no file read).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// Its key (`SessionInfo::key`): its rows in `state.db`. None: nothing is saved.
    pub key: Option<String>,
    pub program: Option<Program>,
    pub alive: bool,
    /// The agent's conversation, and the folder it last ran in, from its link.
    pub conversation_id: Option<String>,
    pub link_cwd: Option<String>,
    /// The folder the tab started in.
    pub start_cwd: Option<String>,
    /// Kaava's isolated session (`claude --worktree`): its branch.
    pub isolated: Option<String>,
    /// An isolated session's own worktree folder (`<repo>\.claude\worktrees\<name>`), if known.
    pub own_worktree: Option<String>,
}

impl Facts {
    /// The folder the session works in: where it last ran, else where it started.
    pub fn folder(&self) -> Option<PathBuf> {
        self.link_cwd.as_deref().or(self.start_cwd.as_deref()).map(PathBuf::from).filter(|p| p.is_dir())
    }

    /// The Claude worktree the session works in (its top folder), still there: the one its link
    /// names, else its start folder's, else its own (an isolated session's). None: no worktree.
    pub fn worktree(&self) -> Option<PathBuf> {
        [self.link_cwd.as_deref(), self.start_cwd.as_deref(), self.own_worktree.as_deref()].into_iter().flatten().find_map(|f| claude_agent::worktree::worktree_home(Path::new(f)).map(|h| h.top).filter(|t| t.is_dir()))
    }

    /// A Chief of Staff lead's worktree (E2E run 4): [`Self::worktree`], else the one its
    /// transcript at `transcript` last named, still there. A lead ended by `/exit` had its link and
    /// its transcript moved to the main checkout (its start folder too, for `claude --worktree`
    /// typed there), and its review read the main checkout's uncommitted files.
    pub fn lead_worktree(&self, transcript: Option<&Path>) -> Option<PathBuf> {
        self.worktree().or_else(|| {
            let named = claude_agent::locate::worktree_path(transcript?)?;
            claude_agent::worktree::worktree_home(Path::new(&named)).map(|h| h.top).filter(|t| t.is_dir())
        })
    }

    /// Its transcript, found in Claude's folder (read-only).
    pub fn transcript(&self) -> Option<PathBuf> {
        let conv = self.conversation_id.as_deref()?;
        claude_agent::locate::transcript(&claude_agent::claude_dir(None)?, conv, self.link_cwd.as_deref().or(self.start_cwd.as_deref()))
    }
}

/// A Chief of Staff lead's base (E2E run 3, 2026-11-28): where its worktree's branch, at `worktree`,
/// last met the main checkout's commit (`merge-base <main HEAD> HEAD`, through `git.rs`; the main
/// checkout's `HEAD` read from its git folder's files). The review then holds the whole
/// integration branch, not one file of the main checkout. None: no worktree, or git said nothing.
pub fn lead_base(worktree: &Path) -> Option<String> {
    let home = claude_agent::worktree::worktree_home(worktree)?;
    let main = crate::repo::GitFiles::find(&home.repo)?.head()?;
    crate::git::merge_base(worktree, &main)
}

/// The transcript now, against checkpoint `cp`: its length, and the time its window starts at.
fn now_of(facts: &Facts, transcript: Option<&Path>, cp: Option<&marks::Checkpoint>) -> marks::Now {
    let mut now = marks::Now { conversation_id: facts.conversation_id.clone(), ..marks::Now::default() };
    let Some(path) = transcript else { return now };
    let Ok(len) = std::fs::metadata(path).map(|m| m.len()) else { return now };
    now.len = Some(len);
    let from = marks::window_offset(cp, &now);
    if let Ok((len, at)) = claude_agent::transcript::first_time_after(path, from) {
        (now.len, now.first_at) = (Some(len), at);
    }
    now
}

/// Session `id`'s mark now, against checkpoint `cp`.
pub fn mark_of(facts: &Facts, cp: Option<&marks::Checkpoint>) -> marks::Mark {
    marks::mark(cp, &now_of(facts, facts.transcript().as_deref(), cp))
}

/// Approve (RV6): writes session `id`'s checkpoint, and keeps it in `hub`. Runs no git: `HEAD` is
/// read from the git folder's files. The reply ([`ServerMsg::Reviewed`]) and the new mark, which
/// the caller sends in that order ([`marks::Hub::publish`]).
///
/// `seen_to` (the phone companion plan, §4.1): the `window.to_at` of the review the user saw. If
/// the transcript is not the length that review covered ([`marks::Hub::check_seen`]), nothing is
/// written and the reply is [`ServerMsg::ReviewRefused`] (no mark). The length is read once, and
/// the checkpoint written is that length: nothing the user didn't see is covered.
pub fn approve(manager: &SessionManager, hub: &marks::Hub, id: SessionId, at: u64, seen_to: Option<u64>) -> Result<(ServerMsg, Option<marks::Mark>)> {
    let Some(facts) = manager.review_facts(id) else {
        return match seen_to {
            Some(_) => Ok((ServerMsg::ReviewRefused { session_id: id, reason: kaava_ipc::ReviewRefusal::Unknown }, None)),
            None => Err(anyhow!("no session {id}")),
        };
    };
    let key = facts.key.clone().ok_or_else(|| anyhow!("session {id} is not saved: nothing to mark"))?;
    let store = Arc::clone(manager.store().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))?);
    let transcript = facts.transcript();
    let len = transcript.as_deref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len());
    if let Some(seen_to) = seen_to
        && let Some(reason) = hub.check_seen(id, seen_to, len)
    {
        return Ok((ServerMsg::ReviewRefused { session_id: id, reason }, None));
    }
    let files = facts.folder().and_then(|f| crate::repo::GitFiles::find(&f));
    let head = files.as_ref().and_then(|g| g.head());
    let cp = marks::Checkpoint { conversation_id: facts.conversation_id.clone(), transcript_offset: len, head, at };
    let row = cp.clone();
    store.exec(move |db| marks::approve(db, &key, &row))?;
    hub.set_checkpoint(id, cp.clone());
    // The next window starts here: so does its stash count (the reflog, read; no spawn).
    if let Some(g) = &files {
        hub.set_stash_start(id, crate::git::stash_count(&g.common));
    }
    let mark = marks::mark(Some(&cp), &now_of(&facts, transcript.as_deref(), Some(&cp)));
    Ok((ServerMsg::Reviewed { session_id: id, at }, Some(mark)))
}

/// A lead's window (see [`lead_base`]): from its last Approve, if any (its prompts, its checks and
/// edits in it), but its changes against merge base `mb` (shown as where its worktree began).
pub fn lead_window(w: assemble::WindowIn, mb: String) -> assemble::WindowIn {
    assemble::WindowIn { checkpoint: w.checkpoint.map(|(at, _)| (at, None)), spawn_head: None, worktree_origin: Some(mb), first_at: w.first_at }
}

/// Every agent session's mark, the checkpoints loaded into `hub` (one query).
pub fn marks_all(manager: &SessionManager, hub: &marks::Hub) -> Vec<(SessionId, marks::Mark)> {
    let saved = manager.store().and_then(|s| s.exec(marks::latest_all).ok()).unwrap_or_default();
    let mut out = Vec::new();
    for id in manager.agent_sessions() {
        let Some(facts) = manager.review_facts(id) else { continue };
        let cp = facts.key.as_ref().and_then(|k| saved.get(k)).cloned();
        if let Some(cp) = &cp {
            hub.set_checkpoint(id, cp.clone());
        }
        out.push((id, mark_of(&facts, cp.as_ref())));
    }
    out
}

/// The Spy saw session `id` change: an open card's review is built again (at most 2 a second);
/// a reviewed session whose transcript grew is unreviewed now. A session already unreviewed stays
/// so until its next Approve (nothing is read for it).
pub fn spy_changed(manager: &Arc<SessionManager>, hub: &Arc<marks::Hub>, id: SessionId) {
    if !hub.open_for(id).is_empty() {
        refresh(manager, hub, id);
    }
    if !hub.watched() || hub.told(id).is_some_and(|m| m.unreviewed_since.is_some()) {
        return;
    }
    let Some(facts) = manager.review_facts(id) else { return };
    if !facts.program.and_then(crate::agents::for_program).is_some_and(|a| a.caps().transcript) {
        return;
    }
    let cp = hub.checkpoint(id);
    hub.publish(id, mark_of(&facts, cp.as_ref()));
}

/// The least time between two reviews of one session sent to its open cards.
pub const REVIEW_GAP: std::time::Duration = std::time::Duration::from_millis(500);

/// Builds session `id`'s review again for its open cards, coalesced: at most one waits, and two
/// go out at least [`REVIEW_GAP`] apart. An unchanged review is not sent again.
pub fn refresh(manager: &Arc<SessionManager>, hub: &Arc<marks::Hub>, id: SessionId) {
    let Some(wait) = hub.schedule(id, REVIEW_GAP) else { return };
    let (m, h) = (Arc::downgrade(manager), Arc::downgrade(hub));
    let _ = std::thread::Builder::new().name("review".into()).spawn(move || {
        std::thread::sleep(wait);
        let (Some(m), Some(h)) = (m.upgrade(), h.upgrade()) else { return };
        let before = h.last(id);
        let Ok(r) = review(&m, &h, m.radar().as_ref(), id, claude_agent::clock::now_ms()) else { return };
        if before.as_ref() != Some(&r) {
            for b in h.open_for(id) {
                b.send(ServerMsg::Review { session_id: id, review: Box::new(r.clone()) });
            }
        }
    });
}

/// Runs `read` here and `git`, if any, on a thread of its own (below normal priority) at the same
/// time: the review's transcript window and its git reads (V6 cold). `git`'s result is `None` if
/// it was not given or its thread panicked.
fn alongside<R, G: Send>(git: Option<impl FnOnce() -> G + Send>, read: impl FnOnce() -> R) -> (R, Option<G>) {
    std::thread::scope(|s| {
        let git = git.map(|g| {
            s.spawn(move || {
                let _low = crate::session::BelowNormal::enter();
                g()
            })
        });
        let read = read();
        (read, git.and_then(|h| h.join().ok()))
    })
}

/// Session `id`'s review (Task 3): its facts gathered ([`sources`]) and assembled
/// ([`assemble::assemble`]); one at a time, below normal priority, cached by what it depends on
/// ([`marks::CacheKey`]). Read-only: four git reads at most (`git.rs`), a fifth, `merge-base`, for
/// a Chief of Staff lead ([`lead_base`]), the transcript read.
pub fn review(manager: &SessionManager, hub: &marks::Hub, touches: &dyn sources::Touches, id: SessionId, now: u64) -> Result<kaava_ipc::review::Review> {
    use kaava_ipc::review::{Missing, ReviewState};
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let _low = crate::session::BelowNormal::enter();
    let facts = manager.review_facts(id).ok_or_else(|| anyhow!("no session {id}"))?;
    // A card closed while this builds drops what it would cache (RV11).
    let epoch = hub.epoch(id);
    let store = manager.store().cloned();
    let cp = hub.checkpoint(id).or_else(|| {
        let (s, k) = (store.as_ref()?, facts.key.clone()?);
        let cp = s.exec(move |db| marks::latest(db, &k)).ok().flatten()?;
        hub.set_checkpoint(id, cp.clone());
        Some(cp)
    });
    // A checkpoint of another conversation (a `/clear` since) covers nothing of this one.
    let cp = cp.filter(|c| facts.conversation_id.is_none() || c.conversation_id == facts.conversation_id);
    let transcript = facts.transcript();
    let tnow = now_of(&facts, transcript.as_deref(), cp.as_ref());
    // A Chief of Staff lead (E2E run 3): its own worktree, read whole against its merge base (the
    // run's card said "Changes 1 file +1", the main checkout's `.gitignore`, for 16 commits).
    // A lead ended by `/exit` (its link moved to the main checkout) or resumed in a new tab (E2E
    // run 4): known by its tab or its conversation, its worktree from its transcript if need be.
    let lead = hub.is_lead(id, facts.conversation_id.as_deref()).then(|| facts.lead_worktree(transcript.as_deref())).flatten();
    let files = lead.clone().or_else(|| facts.folder()).and_then(|f| crate::repo::GitFiles::find(&f));
    let head = files.as_ref().and_then(|g| g.head());
    let stash_now = files.as_ref().map(|g| crate::git::stash_count(&g.common));
    let touched = touches.touched_files(id);
    let told = hub.told(id);
    // The Spy's build and test facts (its plan, Task 11): each session's latest run of each
    // runner in this worktree; the assembler keeps this session's, in the window.
    let checks = files.as_ref().map(|g| manager.checks().latest(&g.root)).unwrap_or_default();
    let key: marks::CacheKey = (
        tnow.len,
        head,
        files.as_ref().and_then(|g| crate::repo::mtime(&g.git_dir.join("index"))),
        stash_now,
        (touched.len(), touched.iter().map(|t| t.at).max().unwrap_or(0)),
        (told, cp.as_ref().map(|c| c.at)),
        checks.clone(),
        lead.is_some(),
    );
    // "Changes asked" (Task 7; the controller plan's M1.2): Kaava typed a message into it since the
    // checkpoint. Not in the cache key: applied to a cached review as to a new one.
    let asked = manager.receipts().asked_since(id, cp.as_ref().map(|c| c.at));
    let asked = |mut r: kaava_ipc::review::Review| {
        if asked && matches!(r.state, ReviewState::Done | ReviewState::Ended) {
            r.state = ReviewState::ChangesAsked;
        }
        r
    };
    if let Some(r) = hub.cached(id, &key) {
        hub.note_seen(id, r.window.to_at, tnow.len);
        return Ok(asked(r));
    }
    let since = cp.as_ref().map(|c| c.at);
    let spawn_head = match (&store, facts.key.clone()) {
        (Some(s), Some(k)) => s.exec(move |db| crate::state::records::session_spawn_git_of(db, &k)).ok().and_then(|(h, _)| h),
        _ => None,
    };
    let mb = lead.as_deref().and_then(lead_base);
    let window_of = |first_at: Option<u64>, worktree_origin: Option<String>| {
        let w = assemble::WindowIn { checkpoint: cp.as_ref().map(|c| (c.at, c.head.clone())), spawn_head: spawn_head.clone(), worktree_origin, first_at };
        match &mb {
            Some(mb) => lead_window(w, mb.clone()),
            None => w,
        }
    };
    let git_of = |base: Option<&str>| files.as_ref().map(|g| sources::git_facts(g, base, assemble::FILES_MAX));
    // The base, when it is known before the transcript is read (a checkpoint's `HEAD`, the
    // spawn's, a lead's merge base: all but a worktree's origin, which the transcript names): the
    // four git reads run while the transcript's window is read, not after it (V6 cold: a 64 MiB
    // window and a large repository's reads, each a good part of the wait).
    let (early, _) = assemble::base(&window_of(None, None));
    let (read, early_git) = alongside(early.as_deref().filter(|_| files.is_some()).map(|b| move || git_of(Some(b))), || {
        transcript.as_deref().map(|p| sources::read_window(p, marks::window_offset(cp.as_ref(), &tnow), facts.conversation_id.as_deref().unwrap_or_default(), since))
    });
    let window_read = read.as_ref().and_then(|r| r.as_ref().ok()).cloned().unwrap_or_default();
    let prompts = match (&facts.conversation_id, &read) {
        (None, _) => Err(Missing::NotLinked),
        (Some(_), None | Some(Err(_))) => Err(Missing::TranscriptRemoved),
        (Some(_), Some(Ok(w))) => Ok(w.prompts.clone()),
    };
    let window = window_of(window_read.first_at, window_read.worktree_origin.clone());
    let (base, _) = assemble::base(&window);
    let git = match early_git {
        Some(g) if base == early => g,
        _ => git_of(base.as_deref()),
    };
    let state = match told {
        Some(m) if m.reviewed_at.is_some() && m.unreviewed_since.is_none() => ReviewState::Reviewed,
        _ if facts.alive => ReviewState::Done,
        _ => ReviewState::Ended,
    };
    let inputs = assemble::Inputs {
        session_id: id,
        state: Some(state),
        now,
        window,
        prompts: Some(prompts),
        // A session in a Claude worktree (a lead's own, E2E run 3) is in its own copy.
        own_copy: facts.isolated.is_some() || window_read.worktree_origin.is_some() || lead.is_some() || files.as_ref().is_some_and(|g| claude_agent::worktree::worktree_home(&g.root).is_some()),
        branch: facts.isolated.clone().or_else(|| files.as_ref().and_then(|g| g.branch())),
        root: files.as_ref().map(|g| g.root.to_string_lossy().into_owned()),
        edits: window_read.edits,
        touched,
        git,
        checks,
        lost: window_read.lost,
        interrupted: window_read.interrupted,
        failed_children: window_read.failed_children,
        stash: stash_now.map(|n| (hub.stash_start(id, n), n)),
    };
    let r = assemble::assemble(&inputs);
    // What an Approve's `seen_to` names: this review covered the transcript at this length.
    hub.note_seen(id, r.window.to_at, tnow.len);
    hub.cache(id, epoch, key, r.clone());
    Ok(asked(r))
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::alongside;

    /// V6 cold: the transcript's window and the git reads run at the same time (each waits for
    /// the other to have started: one after the other, the first would wait in vain), and a review
    /// with no base known early runs no thread.
    #[test]
    fn the_transcript_and_the_git_reads_run_at_once() {
        let (to_git, from_read) = mpsc::channel();
        let (to_read, from_git) = mpsc::channel();
        let (read, git) = alongside(
            Some(move || {
                to_read.send(()).unwrap();
                from_read.recv_timeout(Duration::from_secs(5)).is_ok()
            }),
            move || {
                to_git.send(()).unwrap();
                from_git.recv_timeout(Duration::from_secs(5)).is_ok()
            },
        );
        assert_eq!((read, git), (true, Some(true)), "the git reads waited for the transcript, or it for them");
        let here = std::thread::current().id();
        let (read, git) = alongside(None::<fn() -> u8>, || std::thread::current().id());
        assert_eq!((read, git), (here, None), "the transcript read off this thread, or git run with no base");
    }
}
