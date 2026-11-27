//! A tab's link to its agent's conversation (the adapters plan, §2.2 and Task A3), read-only: the
//! [`Linker`] an adapter gives ([`super::Adapter::linker`]) follows its tabs' processes and says
//! each change of their link ([`Change`]). The session manager's `LinkHub` makes one per adapter,
//! at that adapter's first tab, and none while no agent tab has run (idle costs nothing).
//! Claude's is its pid-file watch (`agents::claude::watch::PidWatch`, matched by
//! `agents::claude::link`).

use std::{path::Path, time::Instant};

pub type SessionId = u32;

/// What changed in a tab's link (Claude's matcher's, L1-L18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Linked to conversation `id`, working in `cwd`. `new_conversation`: another conversation
    /// than the one it was linked to (`/clear`, `/resume`), or its first.
    Linked { id: String, cwd: Option<String>, new_conversation: bool },
    /// It will not be linked (no conversation came, or its process is not the agent).
    NotLinked,
}

/// Told each change of a tab's link (outside the linker's lock).
pub type Report = Box<dyn Fn(SessionId, Change) + Send + Sync>;
/// Whether a tab's terminal shows its agent at its prompt (the cursor shown, a title set).
pub type AtPrompt = Box<dyn Fn(SessionId) -> bool + Send + Sync>;
/// Told what each accepted read of a tab's process says it waits for, if anything, and its status
/// word (Claude's pid file's `waitingFor` and `status`): the Spy's and the collision radar's
/// (outside the linker's lock).
pub type OnStatus = Box<dyn Fn(SessionId, Option<String>, Option<String>) + Send + Sync>;

/// A tab's process, as its linker follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabProcess {
    pub id: SessionId,
    pub pid: u32,
    /// Its creation time (FILETIME ticks): a reused PID is another process.
    pub proc_start: u64,
    /// When the tab was started (its link's timeout counts from it).
    pub spawned: Instant,
    /// The folder it was started in (Codex's linker matches a rollout's `cwd` to it).
    pub cwd: Option<String>,
}

/// An adapter's linker (see the module docs): its own thread and watches, made only while a tab
/// of its agent runs.
pub trait Linker: Send + Sync {
    /// Follows `tab` with its agent's folder `home`; `known`: the conversation (and its folder) a
    /// Resume is linked to from the start, else it is pending.
    fn track(&self, tab: TabProcess, home: &Path, known: Option<(String, Option<String>)>);
    /// Stops following tab `id` (its process ended).
    fn untrack(&self, id: SessionId);
    /// Tells `f` each status its reads say (once; a second hook is ignored).
    fn on_status(&self, f: OnStatus);
    /// Files it has read so far (tests).
    fn reads(&self) -> u64;
    /// Stops its thread and its watches.
    fn stop(&self);
}
