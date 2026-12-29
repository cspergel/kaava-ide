//! Codex's matcher (the adapters plan, §2.3 and Task C2), pure: the Codex tabs Kaava started (their
//! folder and spawn time), each new rollout's `session_meta` and the clock in; each tab's link out.
//! No file, thread or clock of its own, so the whole matrix (K1-K10, `tests/codex_link.rs`) runs
//! without a process.
//!
//! **Codex keeps no pid file** (openai/codex `57b493a`: nothing maps a process to its session; see
//! `tests/fixtures/codex/README.md`), so a tab is linked by its folder and its time:
//! - **A new rollout** whose `session_meta` is the TUI's (`source: cli`, no parent thread), whose
//!   `cwd` is a pending tab's folder and whose start (`session_meta.timestamp`) is at or after that
//!   tab's spawn, links the latest such tab (K1, K4). One that started before every tab's spawn is
//!   another terminal's (K2).
//! - **Ambiguous is not linked** (P8): two open tabs in that folder spawned within [`AMBIGUOUS`] of
//!   each other, both before the rollout, are both "not linked", for good (K3). Choose
//!   conversation… is the way out.
//! - **A new rollout in a folder with no pending tab** (`/new` in a running Codex, K5): the folder's
//!   one Codex tab, linked, relinks to it; with two or more there, every linked one that could have
//!   made it is unlinked, since which did can't be told (K6).
//!   If it was a tab's that was not followed yet (a Codex typed in a shell is, only once its process
//!   is found), that tab takes it when it is, and the others get back what they had.
//! - **Not linked** once pending [`NOT_LINKED_AFTER`] at its prompt (K10). Codex makes its rollout
//!   only once the session has something to keep, so a tab sat at its prompt has none yet: a
//!   rollout that comes later still links it.
//! - **A Resume** (`codex resume <id>`) is linked from the start (K8); its rollout gets no new
//!   `session_meta` (a resume appends), and a rollout of a conversation a tab is linked to changes
//!   nothing.
//!
//! A rollout another program started in the same folder after a tab's spawn is indistinguishable
//! from the tab's own: the risk the plan's §8 (3) names. Verify every rule with H-P1.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use super::{fold_dir, rollout::Meta};
pub use crate::agents::link::{Change, SessionId};

/// Two tabs spawned closer than this in one folder can't be told apart by a rollout's start.
pub const AMBIGUOUS: Duration = Duration::from_secs(10);
/// How long a tab may be pending, at its prompt, before it is said to be not linked.
pub const NOT_LINKED_AFTER: Duration = Duration::from_secs(120);
/// How often a tab past [`NOT_LINKED_AFTER`] that is not at its prompt is looked at again.
pub const READY_CHECK: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Pending,
    Linked { id: String, cwd: Option<String> },
    /// Not linked: `open` while a later rollout may still link it (it timed out at its prompt);
    /// not, once it was ambiguous or unlinked.
    NotLinked { open: bool },
}

#[derive(Debug, Clone)]
struct Tab {
    folder: String,
    spawned_ms: u64,
    state: State,
    /// When a pending tab is looked at next for [`NOT_LINKED_AFTER`].
    check_at: Instant,
}

impl Tab {
    fn takes_new(&self) -> bool {
        matches!(self.state, State::Pending | State::NotLinked { open: true })
    }
}

/// Every Codex tab a linker follows.
#[derive(Debug, Default)]
pub struct Matcher {
    tabs: BTreeMap<SessionId, Tab>,
    /// The last rollout taken for a running Codex's `/new`, and what each tab it changed was before.
    last_new: Option<(Meta, Vec<(SessionId, State)>)>,
}

impl Matcher {
    /// Follows tab `id`, started in folder `cwd` at `spawned_ms` (Unix ms; `started` the same
    /// moment on the monotonic clock); `known`: the conversation a Resume is linked to from the start.
    /// Returns what changes: a rollout taken for another tab's `/new` may be this one's.
    pub fn track(&mut self, id: SessionId, cwd: &str, spawned_ms: u64, started: Instant, known: Option<(String, Option<String>)>) -> Vec<(SessionId, Change)> {
        let state = match known {
            Some((id, cwd)) => State::Linked { id, cwd },
            None => State::Pending,
        };
        let fresh = state == State::Pending;
        self.tabs.insert(id, Tab { folder: fold_dir(cwd), spawned_ms, state, check_at: started + NOT_LINKED_AFTER });
        match self.last_new.take_if(|(m, was)| fresh && fold_dir(&m.cwd) == fold_dir(cwd) && spawned_ms <= m.at_ms && !was.iter().any(|(w, _)| *w == id)) {
            Some((m, was)) => self.give_back(id, m, was),
            None => Vec::new(),
        }
    }

    /// Rollout `m`, taken for a `/new` of the tabs in `was`, is tab `id`'s own.
    fn give_back(&mut self, id: SessionId, m: Meta, was: Vec<(SessionId, State)>) -> Vec<(SessionId, Change)> {
        let mut out = Vec::new();
        for (other, before) in was {
            let Some(t) = self.tabs.get_mut(&other) else { continue };
            let untouched = match &t.state {
                State::Linked { id, .. } => *id == m.id,
                s => *s == State::NotLinked { open: false },
            };
            if let (true, State::Linked { id, cwd }) = (untouched, &before) {
                out.push((other, Change::Linked { id: id.clone(), cwd: cwd.clone(), new_conversation: false }));
                t.state = before;
            }
        }
        self.tabs.get_mut(&id).expect("just tracked").state = State::Linked { id: m.id.clone(), cwd: Some(m.cwd.clone()) };
        out.push((id, Change::Linked { id: m.id, cwd: Some(m.cwd), new_conversation: true }));
        out
    }

    pub fn untrack(&mut self, id: SessionId) {
        self.tabs.remove(&id);
    }

    pub fn state(&self, id: SessionId) -> Option<&State> {
        self.tabs.get(&id).map(|t| &t.state)
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// The earliest spawn of a tab followed (Unix ms): rollouts made before it are no tab's.
    pub fn earliest_ms(&self) -> Option<u64> {
        self.tabs.values().map(|t| t.spawned_ms).min()
    }

    /// What a new rollout's `session_meta` `m` changes (see the module docs).
    pub fn rollout(&mut self, m: &Meta) -> Vec<(SessionId, Change)> {
        if !m.interactive || self.tabs.values().any(|t| matches!(&t.state, State::Linked { id, .. } if id.eq_ignore_ascii_case(&m.id))) {
            return Vec::new();
        }
        let folder = fold_dir(&m.cwd);
        let open: Vec<(SessionId, u64)> = self.tabs.iter().filter(|(_, t)| t.folder == folder && t.takes_new() && t.spawned_ms <= m.at_ms).map(|(id, t)| (*id, t.spawned_ms)).collect();
        let mut out = Vec::new();
        if let Some(&(chosen, at)) = open.iter().max_by_key(|(id, at)| (*at, *id)) {
            let rivals: Vec<SessionId> = open.iter().filter(|(id, other)| *id != chosen && at - other < AMBIGUOUS.as_millis() as u64).map(|(id, _)| *id).collect();
            if rivals.is_empty() {
                self.tabs.get_mut(&chosen).unwrap().state = State::Linked { id: m.id.clone(), cwd: Some(m.cwd.clone()) };
                out.push((chosen, Change::Linked { id: m.id.clone(), cwd: Some(m.cwd.clone()), new_conversation: true }));
            } else {
                for id in rivals.into_iter().chain([chosen]) {
                    let t = self.tabs.get_mut(&id).unwrap();
                    let said = matches!(t.state, State::NotLinked { .. });
                    t.state = State::NotLinked { open: false };
                    if !said {
                        out.push((id, Change::NotLinked));
                    }
                }
            }
            return out;
        }
        // No tab waits for it: a running Codex's `/new` (K5, K6).
        let here: Vec<SessionId> = self.tabs.iter().filter(|(_, t)| t.folder == folder).map(|(id, _)| *id).collect();
        let made: Vec<SessionId> = here.iter().copied().filter(|id| self.tabs[id].spawned_ms <= m.at_ms && matches!(self.tabs[id].state, State::Linked { .. })).collect();
        self.last_new = Some((m.clone(), made.iter().map(|id| (*id, self.tabs[id].state.clone())).collect()));
        match (here.len(), made.as_slice()) {
            (1, [only]) => {
                self.tabs.get_mut(only).unwrap().state = State::Linked { id: m.id.clone(), cwd: Some(m.cwd.clone()) };
                out.push((*only, Change::Linked { id: m.id.clone(), cwd: Some(m.cwd.clone()), new_conversation: true }));
            }
            (n, made) if n > 1 => {
                for id in made {
                    self.tabs.get_mut(id).unwrap().state = State::NotLinked { open: false };
                    out.push((*id, Change::NotLinked));
                }
            }
            _ => {}
        }
        out
    }

    /// The pending tabs whose time is up: "not linked" if `at_prompt` says the tab shows Codex at
    /// its prompt, else looked at again [`READY_CHECK`] later.
    pub fn tick(&mut self, now: Instant, at_prompt: &dyn Fn(SessionId) -> bool) -> Vec<(SessionId, Change)> {
        let mut out = Vec::new();
        for (id, t) in self.tabs.iter_mut().filter(|(_, t)| t.state == State::Pending && t.check_at <= now) {
            if at_prompt(*id) {
                t.state = State::NotLinked { open: true };
                out.push((*id, Change::NotLinked));
            } else {
                t.check_at = now + READY_CHECK;
            }
        }
        out
    }

    /// When [`Self::tick`] has something to do next: `None` while no tab is pending.
    pub fn deadline(&self) -> Option<Instant> {
        self.tabs.values().filter(|t| t.state == State::Pending).map(|t| t.check_at).min()
    }

    /// A tab could still take a new rollout as its own: the linker's watch is needed.
    pub fn waiting(&self) -> bool {
        self.tabs.values().any(Tab::takes_new) || self.tabs.values().any(|t| matches!(t.state, State::Linked { .. }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_starts_pending_and_its_check_is_its_timeout() {
        let now = Instant::now();
        let mut m = Matcher::default();
        m.track(1, r"C:\w", 1000, now, None);
        assert_eq!(m.state(1), Some(&State::Pending));
        assert_eq!(m.deadline(), Some(now + NOT_LINKED_AFTER));
        m.track(2, r"C:\w", 1000, now, Some(("c".into(), None)));
        assert_eq!(m.state(2), Some(&State::Linked { id: "c".into(), cwd: None }));
    }

    /// Found 2026-12-29, must fail: `codex "do this"` typed in a shell made its rollout before the shell was
    /// followed; the folder's other Codex tab was given it, and the shell was never linked.
    #[test]
    fn a_rollout_read_before_its_own_tab_is_followed_goes_to_that_tab() {
        let now = Instant::now();
        let meta = |id: &str, at_ms| Meta { id: id.into(), cwd: r"C:\w".into(), at_ms, interactive: true, ..Default::default() };
        let linked = |id: &str| State::Linked { id: id.into(), cwd: Some(r"C:\w".into()) };
        for others in [1, 2] {
            let mut m = Matcher::default();
            for t in 1..=others {
                assert_eq!(m.track(t, r"C:\w", 1000, now, Some((format!("c{t}"), Some(r"C:\w".into())))), []);
            }
            m.rollout(&meta("mine", 5000));
            let told = m.track(9, r"C:\w", 4900, now, None);
            assert_eq!(told.len() as u32, others + 1);
            assert_eq!(m.state(9), Some(&linked("mine")));
            for t in 1..=others {
                assert_eq!(m.state(t), Some(&linked(&format!("c{t}"))), "it has its own again");
            }
            // Once only.
            assert_eq!(m.track(10, r"C:\w", 4900, now, None), []);
        }
        // One started after the rollout, or in another folder: it was the other's `/new`.
        for (cwd, at) in [(r"C:\w", 5001), (r"C:\x", 4900)] {
            let mut m = Matcher::default();
            m.track(1, r"C:\w", 1000, now, Some(("c1".into(), None)));
            m.rollout(&meta("new", 5000));
            assert_eq!(m.track(9, cwd, at, now, None), []);
            assert_eq!((m.state(1), m.state(9)), (Some(&linked("new")), Some(&State::Pending)));
        }
    }
}
