//! The quota forecaster (`docs/plans/2026-11-27-quota-forecaster.md`): Claude Code usage and its
//! limits, from honest sources only.
//! - [`statusline`]: exact limits, from the samples of the opt-in status-line command (§2.3).
//! - [`snippet`]: the line the user adds to their own Claude settings for that; read-only.
//! - [`model`]: the model and the forecast, pure (Task 4); [`prices`]: its pinned price table.

pub mod model;
pub mod prices;
pub mod snippet;
pub mod statusline;
