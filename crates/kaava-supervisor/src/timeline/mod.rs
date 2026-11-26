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

pub mod capture;
pub mod frame;
pub mod store;
