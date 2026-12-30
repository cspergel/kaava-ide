//! The part of a session that every byte of output passes through: the engine (its screen and history)
//! and the replies and signals read from the output. A crate of its own so that a build can make it for
//! speed and the rest of the supervisor for size (Cargo sets that per package).
//!
//! `kaava_supervisor::{engine, vt}` are these modules.
pub mod engine;
pub mod vt;
