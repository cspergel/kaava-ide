//! The collision radar's actions (docs/plans/2026-11-27-collision-radar.md, Tasks 6 and 7): what
//! the banner's Interrupt one, Hold and Isolate this session send, and what comes back. In a file
//! of its own (as `compose.rs` and `radar.rs`), so `messages.rs` holds only the variants.
//!
//! - **Interrupt** ([`FEATURE_INTERRUPT`], shared with the controller plan's M3.2): Esc (one byte,
//!   `0x1b`) into a Claude tab, only while it is settled Working. Never into Needs you (Esc there
//!   answers the dialog) or Idle (Esc at the prompt clears the user's draft). Nothing else is sent.
//!   Refusals reuse the composer's reasons ([`crate::ReceiptReason`]), plus `not_working`.
//! - **Hold** (the same feature): Kaava stops typing into the session. Composer messages to it wait
//!   in the supervisor (reason `on_hold`) until it is released; its agent's own turn and output go
//!   on as they were, and so do the user's own keys. There is no process suspension.

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::Interrupt`] and [`crate::ClientMsg::SetHold`], answers with
/// [`crate::ServerMsg::Interrupted`] or [`crate::ServerMsg::InterruptRefused`], and sends
/// [`crate::SessionInfo::held`].
pub const FEATURE_INTERRUPT: &str = "interrupt";
