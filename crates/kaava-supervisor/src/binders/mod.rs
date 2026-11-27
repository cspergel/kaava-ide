//! Project binders (docs/plans/2026-11-27-project-binders.md): one saved unit of the folders that
//! belong together, their repositories' worktrees, the tabs in them and their layout.
//!
//! - [`membership`]: which binder a tab is in (PB3, §2.2), pure;
//!
//! Nothing here runs git or writes a file in a project's folders (the plan's hard rules; the
//! repo-safety harness's S5s scans this folder).

pub mod membership;
