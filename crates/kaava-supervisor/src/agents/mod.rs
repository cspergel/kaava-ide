//! What the supervisor knows of the agents its tabs run (Phase 1 plan, Tasks 10 and 11): for
//! Claude Code, which conversation each Claude tab holds, read from Claude's own pid file, and
//! where that conversation's transcript is. Read-only: nothing here ever writes under Claude's
//! folder (gate E14), and a test never reads the user's real one (E10).
//!
//! One agent today, so no adapter trait yet: `claude` is the adapter.

pub mod claude;
