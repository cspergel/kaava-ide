//! The review of an agent's work (docs/plans/2026-11-27-review-cards-timeline.md): read-only facts
//! about what a session was asked, what changed, what it ran and what may be wrong, for its card
//! in the rail. Kaava never commits, merges or pushes from here (N16), never runs a git command
//! that writes (every call goes through `git.rs`), and never writes under Claude's folder.
//!
//! - [`marks`]: Approve (a checkpoint) and the review marks (Task 5).

pub mod marks;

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
}

impl Facts {
    /// The folder the session works in: where it last ran, else where it started.
    pub fn folder(&self) -> Option<PathBuf> {
        self.link_cwd.as_deref().or(self.start_cwd.as_deref()).map(PathBuf::from).filter(|p| p.is_dir())
    }

    /// Its transcript, found in Claude's folder (read-only).
    pub fn transcript(&self) -> Option<PathBuf> {
        let conv = self.conversation_id.as_deref()?;
        claude_agent::locate::transcript(&claude_agent::claude_dir(None)?, conv, self.link_cwd.as_deref().or(self.start_cwd.as_deref()))
    }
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
pub fn approve(manager: &SessionManager, hub: &marks::Hub, id: SessionId, at: u64) -> Result<(ServerMsg, marks::Mark)> {
    let facts = manager.review_facts(id).ok_or_else(|| anyhow!("no session {id}"))?;
    let key = facts.key.clone().ok_or_else(|| anyhow!("session {id} is not saved: nothing to mark"))?;
    let store = Arc::clone(manager.store().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))?);
    let transcript = facts.transcript();
    let len = transcript.as_deref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len());
    let head = facts.folder().and_then(|f| crate::repo::GitFiles::find(&f)).and_then(|g| g.head());
    let cp = marks::Checkpoint { conversation_id: facts.conversation_id.clone(), transcript_offset: len, head, at };
    let row = cp.clone();
    store.exec(move |db| marks::approve(db, &key, &row))?;
    hub.set_checkpoint(id, cp.clone());
    let mark = marks::mark(Some(&cp), &now_of(&facts, transcript.as_deref(), Some(&cp)));
    Ok((ServerMsg::Reviewed { session_id: id, at }, mark))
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

/// The Spy saw session `id` change: a reviewed session whose transcript grew is unreviewed now. A
/// session already unreviewed stays so until its next Approve (nothing is read for it).
pub fn spy_changed(manager: &SessionManager, hub: &marks::Hub, id: SessionId) {
    if !hub.watched() || hub.told(id).is_some_and(|m| m.unreviewed_since.is_some()) {
        return;
    }
    let Some(facts) = manager.review_facts(id) else { return };
    if facts.program != Some(Program::Claude) {
        return;
    }
    let cp = hub.checkpoint(id);
    hub.publish(id, mark_of(&facts, cp.as_ref()));
}
