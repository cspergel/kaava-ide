//! A review by Claude Code (`spawn_review`): the only place that builds its arguments. Claude gets the
//! three tools that read files and search them, and nothing else: no shell, no edits, no web, no
//! subagents, and none of the user's MCP servers (whose tools could change something). The tools are
//! left out, not refused: no permission mode or setting of the user's can bring one back.

/// The built-in tools a review has.
pub const TOOLS: &str = "Read,Grep,Glob";

/// Claude's arguments for a review whose first message is `ask`. `--tools` takes every word up to the
/// next flag, so it is never the last before `ask`.
pub fn args(ask: &str) -> Vec<String> {
    vec!["--tools".into(), TOOLS.into(), "--strict-mcp-config".into(), ask.into()]
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_review_reads_and_the_question_is_no_tool() {
        assert_eq!(super::args("Review it."), ["--tools", "Read,Grep,Glob", "--strict-mcp-config", "Review it."]);
    }
}
