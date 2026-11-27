//! Playbooks and their runs (the controller plan, M2.1-M2.3; MC11-MC16, MC19): the runner's core.
//!
//! - [`format`]: `kaava.playbook/1`, one parser (pure).
//! - [`run`]: a run as a pure state machine: events in, step states and their evidence out.
//! - [`hub`]: one per supervisor, fed by the events it already has; no thread, no timer.
//! - [`store`]: saved playbooks (plain) and runs (sealed) in `state.db`.
//! - [`ops`]: the `playbooks` messages on the supervisor's facts.
//!
//! **Every step is a click** (MC11): the runner only says which step is ready. It never types:
//! nothing in this module calls the send primitive (a source test holds it to that, C11). A ready
//! step's Send fills the composer through its own path, and the user's Enter sends it under MC2
//! and MC3 unchanged. There is no unattended chaining.
//!
//! **Effort and model** (MC16, as "Decided 2026-11-27" changed it): Kaava never types a Claude
//! command for them and never adds a flag. A new step's tab starts exactly `claude` (an isolated
//! one adds only `--worktree <name>`, built only in `worktree.rs`), its model and effort in its
//! environment only, as a launch profile sets variables (`ops::step_env`); to a running tab they
//! are hints.
//!
//! - [`describe`]: Studio's Describe: the `kaava-playbook` block of Claude's reply, read-only.

pub mod describe;
pub mod format;
pub mod hub;
pub mod ops;
pub mod run;
pub mod store;

#[cfg(test)]
mod tests {
    /// C11 and C13 at the source: nothing in the runner types, and nothing in it starts a thread or
    /// arms a timer.
    #[test]
    fn the_runner_never_types_and_has_no_thread_or_timer() {
        let files = [("mod.rs", include_str!("mod.rs")), ("describe.rs", include_str!("describe.rs")), ("format.rs", include_str!("format.rs")), ("run.rs", include_str!("run.rs")), ("hub.rs", include_str!("hub.rs")), ("store.rs", include_str!("store.rs")), ("ops.rs", include_str!("ops.rs"))];
        // Split so this test's own words don't match.
        let typing = [["type", "_checked"].concat(), [".com", "pose("].concat(), ["send", "_input"].concat(), [".wri", "te("].concat(), ["send_", "held"].concat()];
        let waiting = [["thread", "::"].concat(), ["tokio", "::"].concat(), ["sle", "ep("].concat(), ["Cond", "var"].concat(), ["Instant", "::now"].concat(), ["arm", "("].concat()];
        let flags = [["\"--", "model"].concat(), ["\"--", "effort"].concat(), ["\"--", "continue"].concat(), ["\"--", "worktree"].concat(), ["/eff", "ort "].concat(), ["/mod", "el "].concat()];
        for (name, text) in files {
            let code = text.split("#[cfg(test)]").next().unwrap();
            for w in typing.iter().chain(&waiting).chain(&flags) {
                assert!(!code.contains(w.as_str()), "{name} holds {w:?}");
            }
        }
    }
}
