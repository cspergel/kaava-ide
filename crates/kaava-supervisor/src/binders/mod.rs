//! Project binders (docs/plans/2026-11-27-project-binders.md): a project is a binder, one saved
//! unit of the folders that belong together, their repositories' worktrees, the tabs in them and
//! their layout. Kept in `state.db` only (PB6), never in a repository (N6).
//!
//! - [`record`]: the shared types (a binder, a root and its CR4 key, a refusal, PB3's [`record::Via`], the caps);
//! - [`store`]: their rows in `state.db` (Task 1);
//! - [`hub`]: the wiring, the `binders` messages and their watchers (Task 4);
//!
//! Nothing here runs git or writes a file in a project's folders (the plan's hard rules; the
//! repo-safety harness's S5s scans this folder).

pub mod record;
pub mod store;
// The wiring (Task 4).
pub mod hub;

// ---- Lane W-B's modules (the plan's Tasks 2 and 3): `membership`, `worktrees` ----
// - [`membership`]: which binder a tab is in (PB3, §2.2), pure.
// - [`worktrees`]: a repository's linked worktrees, read from its own files (PB5, §2.3).
pub mod membership;
pub mod worktrees;
