//! The session timeline (docs/plans/2026-11-27-review-cards-timeline.md, RV8-RV10, §2.5): screen
//! frames of agent tabs, captured on events and kept sealed in `state.db` for 7 days.
//!
//! - [`frame`]: the visible screen as rows of style runs (the Spy plan's D5), copied under the
//!   session lock and built, encoded, compressed and sealed off it.

pub mod frame;
