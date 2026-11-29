//! Approve and the review marks (the review cards plan, Task 5; RV2, RV6).
//!
//! - **Approve is Kaava's own mark.** It writes one row to `reviews` (a checkpoint: the session's
//!   conversation, its transcript's length, the worktree's `HEAD` read from the git folder's files,
//!   and the time) and nothing else: no git runs, no file but `state.db` is touched, nothing is
//!   committed, merged or pushed (N16).
//! - **A review covers everything since the last Approve,** or since the conversation started when
//!   there was none ([`window_offset`]). A new conversation in the tab (a `/clear`) starts a new
//!   window: an older conversation's checkpoint never covers it.
//! - **The mark** ([`mark`]): reviewed when the transcript has not changed since the checkpoint;
//!   unreviewed since the first record after it when it has. Marks are plain rows (P2): they survive
//!   a relaunch, and go with the session's rows.
//! - **The hub** ([`Hub`]) tells every `watch_reviews` client each session's mark, at once and on
//!   each change. A Spy change of a reviewed session is checked against its checkpoint (one `stat`
//!   and at most one small read); an unreviewed one stays so until its next Approve.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use kaava_ipc::{ServerMsg, SessionId};
use rusqlite::{OptionalExtension, params};

use crate::{backlog::Backlog, state::Db};

/// A session's reviews built ([`Hub::note_seen`]): each `window.to_at`, and the transcript's length.
type Seen = std::collections::VecDeque<(u64, Option<u64>)>;

/// How many reviews of a session an Approve's `seen_to` may name (the newest).
pub const SEEN_KEPT: usize = 8;

/// `seen_to`'s rule (the phone companion plan, §2.6): the review the user saw covered `then`
/// bytes of the transcript (`None`: no such review was built); it is `now` bytes long now. Any
/// growth, one byte too, is `stale`; an unknown review is `unknown`. Never taken on a guess.
pub fn stale(then: Option<Option<u64>>, now: Option<u64>) -> Option<kaava_ipc::ReviewRefusal> {
    match then {
        None => Some(kaava_ipc::ReviewRefusal::Unknown),
        Some(then) if then != now => Some(kaava_ipc::ReviewRefusal::Stale),
        Some(_) => None,
    }
}

/// One Approve: where the session's review stood then. No content (P2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checkpoint {
    pub conversation_id: Option<String>,
    /// The transcript's length then (none: not found).
    pub transcript_offset: Option<u64>,
    /// The worktree's `HEAD` then, a full object id.
    pub head: Option<String>,
    /// Unix ms.
    pub at: u64,
}

/// Writes Approve's row for session `uuid`: its next `seq`. One row; nothing else changes.
pub fn approve(db: &mut Db, uuid: &str, cp: &Checkpoint) -> Result<u32> {
    let tx = db.conn().transaction()?;
    let seq: u32 = tx.query_row("SELECT coalesce(max(seq), 0) + 1 FROM reviews WHERE session_uuid = ?1", [uuid], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO reviews (session_uuid, seq, conversation_id, transcript_offset, head, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![uuid, seq, cp.conversation_id, cp.transcript_offset.map(|o| o as i64), cp.head, cp.at as i64],
    )
    .context("write a review checkpoint")?;
    tx.commit()?;
    Ok(seq)
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Checkpoint> {
    Ok(Checkpoint { conversation_id: r.get(0)?, transcript_offset: r.get::<_, Option<i64>>(1)?.map(|o| o as u64), head: r.get(2)?, at: r.get::<_, i64>(3)? as u64 })
}

/// Session `uuid`'s latest checkpoint.
pub fn latest(db: &mut Db, uuid: &str) -> Result<Option<Checkpoint>> {
    Ok(db
        .conn()
        .query_row("SELECT conversation_id, transcript_offset, head, at FROM reviews WHERE session_uuid = ?1 ORDER BY seq DESC LIMIT 1", [uuid], row)
        .optional()?)
}

/// Every session's latest checkpoint, by session key.
pub fn latest_all(db: &mut Db) -> Result<HashMap<String, Checkpoint>> {
    let mut stmt = db.conn().prepare(
        "SELECT r.conversation_id, r.transcript_offset, r.head, r.at, r.session_uuid FROM reviews r \
         WHERE r.seq = (SELECT max(seq) FROM reviews WHERE session_uuid = r.session_uuid)",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(4)?, row(r)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What the session's transcript says now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Now {
    /// The tab's conversation now (none: not linked).
    pub conversation_id: Option<String>,
    /// Its transcript's length (none: not found).
    pub len: Option<u64>,
    /// The time of the first record of the window ([`window_offset`]), when one has a time.
    pub first_at: Option<u64>,
}

/// A session's mark, as [`ServerMsg::ReviewMark`] carries it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mark {
    pub reviewed_at: Option<u64>,
    pub unreviewed_since: Option<u64>,
}

impl Mark {
    pub fn msg(self, session_id: SessionId) -> ServerMsg {
        ServerMsg::ReviewMark { session_id, reviewed_at: self.reviewed_at, unreviewed_since: self.unreviewed_since }
    }
}

/// The checkpoint applies to the conversation now: the same one (or neither is linked).
fn same_conversation(cp: &Checkpoint, now: &Now) -> bool {
    now.conversation_id.is_none() || cp.conversation_id == now.conversation_id
}

/// Where the review's window starts in the transcript now: the checkpoint's offset when it is of
/// this conversation and the transcript still reaches it; else its start (RV2).
pub fn window_offset(cp: Option<&Checkpoint>, now: &Now) -> u64 {
    match (cp, now.len) {
        (Some(cp), Some(len)) if same_conversation(cp, now) => cp.transcript_offset.filter(|o| *o <= len).unwrap_or(0),
        _ => 0,
    }
}

/// The mark (see the module docs). Unreviewed needs evidence: a transcript with records no
/// checkpoint covers. When the time of the first of them is unknown, the checkpoint's time is the
/// honest bound ("since the last review").
pub fn mark(cp: Option<&Checkpoint>, now: &Now) -> Mark {
    let reviewed_at = cp.map(|c| c.at);
    let Some(len) = now.len.filter(|l| *l > 0) else { return Mark { reviewed_at, unreviewed_since: None } };
    let unreviewed_since = match cp {
        None => now.first_at,
        Some(cp) if !same_conversation(cp, now) => Some(now.first_at.unwrap_or(cp.at)),
        Some(cp) => match cp.transcript_offset {
            Some(o) if o == len => None,
            // Grown since (a new turn), shrunk or replaced (what was reviewed is not what is there).
            Some(_) | None => Some(now.first_at.unwrap_or(cp.at)),
        },
    };
    // Never-approved and no time known: unreviewed, from an unknown time, is still unreviewed.
    let unreviewed_since = unreviewed_since.or_else(|| (cp.is_none() && now.first_at.is_none()).then_some(0));
    Mark { reviewed_at, unreviewed_since }
}

/// The `watch_reviews` clients, the marks they were told, and the checkpoints (loaded once, then
/// kept by Approve).
#[derive(Default)]
pub struct Hub {
    listeners: Mutex<Vec<Arc<Backlog>>>,
    told: Mutex<HashMap<SessionId, Mark>>,
    checkpoints: Mutex<HashMap<SessionId, Checkpoint>>,
    /// Open cards (Task 3): the connections each session's review goes to.
    open: Mutex<HashMap<SessionId, Vec<Arc<Backlog>>>>,
    /// Each session's last review, by its cache key (RV11).
    cache: Mutex<HashMap<SessionId, (CacheKey, kaava_ipc::review::Review)>>,
    /// How many times each session's cache was dropped by its card closing: a review whose build
    /// began before a drop is not cached after it ([`Hub::cache`]).
    drops: Mutex<HashMap<SessionId, u64>>,
    /// The shared stash's size at each session's window start, as first seen (memory only).
    stash_start: Mutex<HashMap<SessionId, u64>>,
    /// The reviews built for each session, by their `window.to_at`, with the transcript's length
    /// each covered (newest last, at most [`SEEN_KEPT`]): what an Approve's `seen_to` names (the
    /// phone companion plan, §4.1). Memory only; kept when the card closes.
    seen: Mutex<HashMap<SessionId, Seen>>,
    /// Sessions whose open review is to be built again (coalesced), and when each was last sent.
    pending: Mutex<HashMap<SessionId, std::time::Instant>>,
    /// Whether a session leads a Chief of Staff goal (the Chief of Staff's watch knows): its review
    /// then reads its worktree branch against its merge base (E2E run 3). Set once.
    leads: std::sync::OnceLock<LeadsFn>,
}

/// Whether a session (its conversation, if linked) is a Chief of Staff lead (see [`Hub::use_leads`]).
pub type LeadsFn = Arc<dyn Fn(SessionId, Option<&str>) -> bool + Send + Sync>;

/// What a review depends on: the transcript's length, `HEAD`, the index's write time, the stash,
/// the touch index's latest edit, the mark and the checkpoint, and the worktree's checks (a run's
/// end, a stale mark). A change of any builds it again.
pub type CacheKey = (Option<u64>, Option<String>, Option<std::time::SystemTime>, Option<u64>, (usize, u64), (Option<Mark>, Option<u64>), Vec<kaava_ipc::Check>, bool);

impl Hub {
    /// From now on, whether a session is a Chief of Staff lead comes from `leads` (set once).
    pub fn use_leads(&self, leads: LeadsFn) {
        let _ = self.leads.set(leads);
    }

    /// Whether session `id` (in conversation `conv`) leads a Chief of Staff goal (none told: no).
    pub fn is_lead(&self, id: SessionId, conv: Option<&str>) -> bool {
        self.leads.get().is_some_and(|f| f(id, conv))
    }

    /// `backlog`'s card for session `id` is open.
    pub fn open(&self, backlog: &Arc<Backlog>, id: SessionId) {
        let mut open = self.open.lock().unwrap();
        let l = open.entry(id).or_default();
        if !l.iter().any(|b| Arc::ptr_eq(b, backlog)) {
            l.push(Arc::clone(backlog));
        }
    }

    /// `backlog`'s card for session `id` closed: its review is dropped once no card shows it.
    pub fn close(&self, backlog: &Arc<Backlog>, id: SessionId) {
        let mut open = self.open.lock().unwrap();
        if let Some(l) = open.get_mut(&id) {
            l.retain(|b| !Arc::ptr_eq(b, backlog) && !b.is_finished());
            if l.is_empty() {
                open.remove(&id);
                let mut drops = self.drops.lock().unwrap();
                *drops.entry(id).or_default() += 1;
                self.cache.lock().unwrap().remove(&id);
            }
        }
    }

    /// The connections whose card for session `id` is open.
    pub fn open_for(&self, id: SessionId) -> Vec<Arc<Backlog>> {
        let mut open = self.open.lock().unwrap();
        let Some(l) = open.get_mut(&id) else { return Vec::new() };
        l.retain(|b| !b.is_finished());
        l.clone()
    }

    pub fn cached(&self, id: SessionId, key: &CacheKey) -> Option<kaava_ipc::review::Review> {
        self.cache.lock().unwrap().get(&id).filter(|(k, _)| k == key).map(|(_, r)| r.clone())
    }

    /// Session `id`'s last review built, whatever its key.
    pub fn last(&self, id: SessionId) -> Option<kaava_ipc::review::Review> {
        self.cache.lock().unwrap().get(&id).map(|(_, r)| r.clone())
    }

    /// Which of session `id`'s cache drops a build beginning now comes after (hand it to
    /// [`Hub::cache`]).
    pub fn epoch(&self, id: SessionId) -> u64 {
        self.drops.lock().unwrap().get(&id).copied().unwrap_or(0)
    }

    /// Keeps `review`, built from what began at `epoch` ([`Hub::epoch`]), unless the card closed
    /// since (RV11: a close drops the review; a build that outlived the close, as the V6 probes'
    /// quick close does, must not put it back, or the next open finds a review read before it).
    pub fn cache(&self, id: SessionId, epoch: u64, key: CacheKey, review: kaava_ipc::review::Review) {
        let drops = self.drops.lock().unwrap();
        if drops.get(&id).copied().unwrap_or(0) != epoch {
            return;
        }
        self.cache.lock().unwrap().insert(id, (key, review));
    }

    /// The stash's size at session `id`'s window start: as recorded (Approve), else `now`, which is
    /// recorded as the start (the first time Kaava looked).
    pub fn stash_start(&self, id: SessionId, now: u64) -> u64 {
        *self.stash_start.lock().unwrap().entry(id).or_insert(now)
    }

    pub fn set_stash_start(&self, id: SessionId, n: u64) {
        self.stash_start.lock().unwrap().insert(id, n);
    }

    /// Whether session `id`'s open review may be built again now (`true`), or is already waiting
    /// (`false`); `wait` is how long to wait first, so that two go out at least `gap` apart.
    pub fn schedule(&self, id: SessionId, gap: std::time::Duration) -> Option<std::time::Duration> {
        let mut p = self.pending.lock().unwrap();
        let now = std::time::Instant::now();
        match p.get(&id) {
            Some(at) if *at > now => None,
            last => {
                let at = last.map_or(now, |l| (*l + gap).max(now));
                p.insert(id, at);
                Some(at - now)
            }
        }
    }

    /// `backlog` is told every mark in `marks` now, and every change from now on.
    pub fn listen(&self, backlog: &Arc<Backlog>, marks: Vec<(SessionId, Mark)>) {
        let mut told = self.told.lock().unwrap();
        for (id, m) in marks {
            backlog.send(m.msg(id));
            told.insert(id, m);
        }
        self.listeners.lock().unwrap().push(Arc::clone(backlog));
    }

    /// Whether any client watches.
    pub fn watched(&self) -> bool {
        let mut l = self.listeners.lock().unwrap();
        l.retain(|b| !b.is_finished());
        !l.is_empty()
    }

    /// Session `id`'s mark is `m`: told to every watcher if it changed.
    pub fn publish(&self, id: SessionId, m: Mark) {
        if self.told.lock().unwrap().insert(id, m) == Some(m) {
            return;
        }
        let mut l = self.listeners.lock().unwrap();
        l.retain(|b| !b.is_finished());
        for b in l.iter() {
            b.send(m.msg(id));
        }
    }

    /// The mark last told for session `id`.
    pub fn told(&self, id: SessionId) -> Option<Mark> {
        self.told.lock().unwrap().get(&id).copied()
    }

    pub fn checkpoint(&self, id: SessionId) -> Option<Checkpoint> {
        self.checkpoints.lock().unwrap().get(&id).cloned()
    }

    /// A review of session `id` up to `to_at` was built over `len` bytes of its transcript.
    pub fn note_seen(&self, id: SessionId, to_at: u64, len: Option<u64>) {
        let mut seen = self.seen.lock().unwrap();
        let l = seen.entry(id).or_default();
        if l.iter().any(|(t, _)| *t == to_at) {
            return;
        }
        l.push_back((to_at, len));
        while l.len() > SEEN_KEPT {
            l.pop_front();
        }
    }

    /// An Approve of session `id` that says the user saw its review up to `seen_to`, with its
    /// transcript `len_now` bytes long now: refused, and why, or taken (`None`).
    pub fn check_seen(&self, id: SessionId, seen_to: u64, len_now: Option<u64>) -> Option<kaava_ipc::ReviewRefusal> {
        let then = self.seen.lock().unwrap().get(&id).and_then(|l| l.iter().find(|(t, _)| *t == seen_to).map(|(_, len)| *len));
        stale(then, len_now)
    }

    pub fn set_checkpoint(&self, id: SessionId, cp: Checkpoint) {
        self.checkpoints.lock().unwrap().insert(id, cp);
    }

    /// Session `id` is gone.
    pub fn removed(&self, id: SessionId) {
        self.told.lock().unwrap().remove(&id);
        self.checkpoints.lock().unwrap().remove(&id);
        self.open.lock().unwrap().remove(&id);
        self.cache.lock().unwrap().remove(&id);
        self.stash_start.lock().unwrap().remove(&id);
        self.seen.lock().unwrap().remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: u64 = 1_764_166_200_000;

    #[test]
    fn seen_to_takes_only_an_unchanged_transcript_of_a_review_that_was_built() {
        use kaava_ipc::ReviewRefusal::{Stale, Unknown};
        let hub = Hub::default();
        hub.note_seen(2, AT, Some(1000));
        assert_eq!(hub.check_seen(2, AT, Some(1000)), None, "unchanged: taken");
        assert_eq!(hub.check_seen(2, AT, Some(1001)), Some(Stale), "one byte past");
        assert_eq!(hub.check_seen(2, AT, Some(999)), Some(Stale), "replaced");
        assert_eq!(hub.check_seen(2, AT, None), Some(Stale), "gone");
        assert_eq!(hub.check_seen(2, AT + 1, Some(1000)), Some(Unknown), "no review of that time");
        assert_eq!(hub.check_seen(3, AT, Some(1000)), Some(Unknown), "another session's");
        // A later review (the transcript grew) is taken by its own time; the earlier stays stale.
        hub.note_seen(2, AT + 5, Some(1500));
        assert_eq!(hub.check_seen(2, AT + 5, Some(1500)), None);
        assert_eq!(hub.check_seen(2, AT, Some(1500)), Some(Stale));
        // No transcript, then and now: nothing grew.
        hub.note_seen(4, AT, None);
        assert_eq!(hub.check_seen(4, AT, None), None);
        // Only the newest SEEN_KEPT are kept.
        for i in 0..SEEN_KEPT as u64 {
            hub.note_seen(2, AT + 100 + i, Some(1500));
        }
        assert_eq!(hub.check_seen(2, AT, Some(1500)), Some(Unknown));
        assert_eq!(hub.check_seen(2, AT + 100, Some(1500)), None);
        hub.removed(2);
        assert_eq!(hub.check_seen(2, AT + 100, Some(1500)), Some(Unknown));
    }

    fn cp(conv: &str, offset: u64) -> Checkpoint {
        Checkpoint { conversation_id: Some(conv.into()), transcript_offset: Some(offset), head: None, at: AT }
    }

    fn now(conv: &str, len: u64, first_at: Option<u64>) -> Now {
        Now { conversation_id: Some(conv.into()), len: Some(len), first_at }
    }

    #[test]
    fn approved_and_unchanged_is_reviewed() {
        assert_eq!(mark(Some(&cp("c", 500)), &now("c", 500, None)), Mark { reviewed_at: Some(AT), unreviewed_since: None });
    }

    /// The boundary: one byte more than the checkpoint saw is a new turn.
    #[test]
    fn a_new_turn_after_approve_is_unreviewed_since_its_first_record() {
        assert_eq!(mark(Some(&cp("c", 500)), &now("c", 501, Some(AT + 60_000))), Mark { reviewed_at: Some(AT), unreviewed_since: Some(AT + 60_000) });
        assert_eq!(mark(Some(&cp("c", 500)), &now("c", 900, None)).unreviewed_since, Some(AT), "no time read: since the last review");
        assert_eq!(mark(Some(&cp("c", 500)), &now("c", 100, None)).unreviewed_since, Some(AT), "a shorter transcript is not what was reviewed");
    }

    #[test]
    fn never_approved_is_unreviewed_from_the_start() {
        assert_eq!(mark(None, &now("c", 900, Some(AT - 5))), Mark { reviewed_at: None, unreviewed_since: Some(AT - 5) });
        assert_eq!(mark(None, &now("c", 900, None)).unreviewed_since, Some(0), "unreviewed, its time unknown");
        assert_eq!(mark(None, &now("c", 0, None)), Mark::default(), "an empty transcript: nothing to review");
        assert_eq!(mark(None, &Now::default()), Mark::default(), "no transcript: nothing known");
    }

    /// A `/clear` (a new conversation in the tab): the old checkpoint never covers it.
    #[test]
    fn a_new_conversation_is_not_covered_by_the_old_checkpoint() {
        let m = mark(Some(&cp("old", 500)), &now("new", 500, Some(AT + 1)));
        assert_eq!(m, Mark { reviewed_at: Some(AT), unreviewed_since: Some(AT + 1) });
        assert_eq!(window_offset(Some(&cp("old", 500)), &now("new", 900, None)), 0);
    }

    /// Approve with no transcript (window from spawn): the checkpoint holds no offset, and a
    /// transcript that appears later is unreviewed.
    #[test]
    fn an_approve_with_no_transcript() {
        let none = Checkpoint { at: AT, ..Checkpoint::default() };
        assert_eq!(mark(Some(&none), &Now::default()), Mark { reviewed_at: Some(AT), unreviewed_since: None });
        assert_eq!(mark(Some(&none), &now("c", 10, None)).unreviewed_since, Some(AT));
        assert_eq!(window_offset(Some(&none), &now("c", 10, None)), 0);
    }

    #[test]
    fn the_window_starts_at_the_checkpoint() {
        assert_eq!(window_offset(None, &now("c", 900, None)), 0);
        assert_eq!(window_offset(Some(&cp("c", 500)), &now("c", 900, None)), 500);
        assert_eq!(window_offset(Some(&cp("c", 500)), &now("c", 500, None)), 500, "the boundary: nothing new");
        assert_eq!(window_offset(Some(&cp("c", 500)), &now("c", 499, None)), 0, "the transcript no longer reaches it");
    }

    fn marks_told(b: &Backlog) -> Vec<serde_json::Value> {
        b.take_control().iter().map(|t| serde_json::from_str::<serde_json::Value>(t).unwrap()).filter(|v| v["type"] == "review_mark").collect()
    }

    /// A watcher is told every mark at once, then each change once: the same mark again is not
    /// sent.
    #[test]
    fn the_hub_tells_a_change_once() {
        let hub = Hub::default();
        assert!(!hub.watched());
        let b = Arc::new(Backlog::new(1 << 20, 1 << 19));
        let reviewed = Mark { reviewed_at: Some(AT), unreviewed_since: None };
        hub.listen(&b, vec![(1, reviewed), (2, Mark::default())]);
        assert!(hub.watched());
        assert_eq!(marks_told(&b), [serde_json::json!({"type": "review_mark", "session_id": 1, "reviewed_at": AT}), serde_json::json!({"type": "review_mark", "session_id": 2})]);
        hub.publish(1, reviewed);
        assert!(marks_told(&b).is_empty(), "no change: nothing sent");
        let new_turn = Mark { reviewed_at: Some(AT), unreviewed_since: Some(AT + 9) };
        hub.publish(1, new_turn);
        assert_eq!(marks_told(&b), [serde_json::json!({"type": "review_mark", "session_id": 1, "reviewed_at": AT, "unreviewed_since": AT + 9})]);
        assert_eq!(hub.told(1), Some(new_turn));
        hub.removed(1);
        assert_eq!(hub.told(1), None);
    }
}
