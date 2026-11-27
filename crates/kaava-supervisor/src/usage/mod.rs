//! The quota forecaster (`docs/plans/2026-11-27-quota-forecaster.md`): Claude Code usage and its
//! limits, from honest sources only.
//! - [`statusline`]: exact limits, from the samples of the opt-in status-line command (§2.3).
//! - [`snippet`]: the line the user adds to their own Claude settings for that; read-only.
//! - [`model`]: the model and the forecast, pure (Task 4); [`prices`]: its pinned price table.
//! - [`reader`]: every transcript on this PC counted once per API message (Task 2), from the
//!   Spy's tail for linked tabs and its own reads for the rest; [`record`] its usage-only parse,
//!   [`dedupe`] its one count per message, [`attrib`] who used it, [`buckets`] its rows in
//!   `state.db`.
//! - [`service`]: the reader, the samples and the model on one thread, and the `usage` messages
//!   (Task 5).

pub mod attrib;
// Codex's rate limits and tokens, from its rollouts (the adapters plan, Task C5).
pub mod codex;
pub mod buckets;
pub mod dedupe;
pub mod model;
pub mod prices;
pub mod reader;
pub mod record;
pub mod service;
pub mod snippet;
pub mod statusline;
