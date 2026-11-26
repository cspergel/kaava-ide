//! The session timeline (docs/plans/2026-11-27-review-cards-timeline.md, RV8-RV10, §2.5): screen
//! frames of agent tabs, captured on events and kept sealed in `state.db` for 7 days.
//!
//! - [`frame`]: the visible screen as rows of style runs (the Spy plan's D5), copied under the
//!   session lock and built, encoded, compressed and sealed off it.
//! - [`capture`]: when a frame is taken (a turn end, Needs you, a prompt, one working frame a
//!   minute, the exit). Pure: the caller says what happened and when. The saver's thread keeps
//!   its deadlines (`session::SaveTimers`): no thread or timer of its own.
//! - [`store`]: the `timeline_frames` rows: written only if they may be when they are written,
//!   held to their caps by thinning, expired by their own time, cleared by Clear.
//! - [`points`]: the `timeline_git` rows (git points), sealed beside the frames.
//! - [`hub`]: the timelines shown to clients (their live events), and the git points' capture
//!   from the repo watcher's changes and the turn ends.

pub mod capture;
pub mod frame;
pub mod hub;
pub mod points;
pub mod store;

use anyhow::{Result, anyhow};
use kaava_ipc::{MAX_TIMELINE_EVENTS, ServerMsg, SessionId, TimelineEvent, TimelineFrame, TimelineGit, TimelineKind};

use crate::session::SessionManager;

/// Session `id`'s events, oldest first ([`ServerMsg::Timeline`]): its frames and git points, at
/// most [`MAX_TIMELINE_EVENTS`], the newest. Read from `state.db` only (no git run, no transcript).
pub fn listing(manager: &SessionManager, id: SessionId) -> Result<ServerMsg> {
    let facts = manager.review_facts(id).ok_or_else(|| anyhow!("no session {id}"))?;
    let store = manager.store().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))?;
    let Some(key) = facts.key else { return Ok(ServerMsg::Timeline { session_id: id, events: Vec::new(), earlier: 0 }) };
    let mut events = store.exec(move |db| {
        let mut out: Vec<TimelineEvent> = store::list(db, &key)?.into_iter().map(|r| TimelineEvent { at: r.at.max(0) as u64, kind: hub::kind_of(r.trigger), reference: r.seq.max(0) as u64 }).collect();
        out.extend(points::list(db, &key)?.into_iter().map(|p| TimelineEvent { at: p.at.max(0) as u64, kind: if p.commit { TimelineKind::Commit } else { TimelineKind::Status }, reference: p.seq.max(0) as u64 }));
        Ok(out)
    })?;
    events.sort_by_key(|e| (e.at, !e.kind.is_frame(), e.reference));
    let earlier = events.len().saturating_sub(MAX_TIMELINE_EVENTS);
    events.drain(..earlier);
    Ok(ServerMsg::Timeline { session_id: id, events, earlier: earlier as u32 })
}

/// Customize's line for the project of folder `path` ([`ServerMsg::TimelineKeeps`]): its switches
/// (`set`: first set to these), what every timeline takes and how long it is kept. On the state
/// thread; a frame is written only if its project keeps it then ([`store::store`]).
pub fn keeps(db: &mut crate::state::Db, path: String, set: Option<(bool, bool)>) -> Result<ServerMsg> {
    if path.is_empty() || path.len() > kaava_ipc::MAX_KEEPS_PATH {
        return Err(anyhow!("bad project folder"));
    }
    if let Some((agents, shells)) = set {
        store::set_project_keeps(db, &path, agents, shells)?;
    }
    let (agents, shells) = store::keeps(db, &path)?;
    let bytes = store::bytes(db)?.max(0) as u64;
    Ok(ServerMsg::TimelineKeeps { path, agents, shells, bytes, days: store::days(db) })
}

/// Session `id`'s frame `frame` (as Peek's screen) and point `git` ([`ServerMsg::TimelineAt`]):
/// each absent when not asked for, gone or unreadable.
pub fn at(manager: &SessionManager, id: SessionId, frame: Option<u64>, git: Option<u64>) -> Result<ServerMsg> {
    let facts = manager.review_facts(id).ok_or_else(|| anyhow!("no session {id}"))?;
    let store = manager.store().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))?;
    let Some(key) = facts.key else { return Ok(ServerMsg::TimelineAt { session_id: id, frame: None, git: None }) };
    let (frame, git) = store.exec(move |db| {
        let seq = |n: u64| i64::try_from(n).ok();
        let f = match frame.and_then(seq) {
            Some(n) => match (store::row(db, &key, n)?, store::load(db, &key, n)) {
                (Some(row), Ok(Some(f))) => Some(TimelineFrame { reference: n as u64, at: row.at.max(0) as u64, kind: hub::kind_of(row.trigger), screen: Box::new(crate::peek::screen(&f)) }),
                _ => None,
            },
            None => None,
        };
        let g = match git.and_then(seq) {
            Some(n) => points::load(db, &key, n).ok().flatten().map(|(at, point)| TimelineGit { reference: n as u64, at: at.max(0) as u64, point }),
            None => None,
        };
        Ok((f, g))
    })?;
    Ok(ServerMsg::TimelineAt { session_id: id, frame, git })
}
