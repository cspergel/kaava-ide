//! Project binders (docs/plans/2026-11-27-project-binders.md): a project is a binder, one saved
//! unit of folders, the worktrees of their repositories, the tabs working in them and a layout.
//! Kept in `state.db` only (PB6), never in a repository (N6). Binders run no git command and write
//! nothing under any root.
//!
//! - [`record`]: the shared types (a binder, a root and its CR4 key, a refusal, PB3's [`record::Via`]).
//! - [`store`]: their rows in `state.db` (Task 1).

pub mod record;
pub mod store;

// ---- Lane W-B's modules (the plan's Tasks 2 and 3): `membership`, `worktrees` ----
// - [`membership`]: which binder a tab is in (PB3, §2.2), pure.
// - [`worktrees`]: a repository's linked worktrees, read from its own files (PB5, §2.3).
pub mod membership;
pub mod worktrees;
