//! A review by Codex CLI (`spawn_review`): the only place that builds its arguments. Its read-only
//! sandbox runs every command (it can read, and run `git diff`), and `never` means it does not ask to
//! leave the sandbox: what the sandbox stops, stays stopped. From openai/codex's
//! `codex-rs/utils/cli/src/shared_options.rs` and `approval_mode_cli_arg.rs` (read 2026-12-26). The
//! user's own MCP servers still start with it: Codex has no flag that leaves them out.

/// Codex's arguments for a review whose first message is `ask` (its `[PROMPT]`).
pub fn args(ask: &str) -> Vec<String> {
    vec!["--sandbox".into(), "read-only".into(), "--ask-for-approval".into(), "never".into(), ask.into()]
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_review_is_held_to_reading() {
        assert_eq!(super::args("Review it."), ["--sandbox", "read-only", "--ask-for-approval", "never", "Review it."]);
    }
}
