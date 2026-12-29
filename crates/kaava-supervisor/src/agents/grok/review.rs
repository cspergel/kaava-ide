//! A review by Grok (`spawn_review`): the only place that builds its arguments. What holds it to reading is
//! what it is given, by its guide (`14-headless-mode.md`, "Tool Filtering" and "Permission Rules", both said
//! to work in the terminal too):
//! - `--tools`: the guide's own read-only set. An entry it did not know would leave the other tools in, so
//! - `--disallowed-tools` (it wins) takes away each that runs, writes, starts another agent, or calls an MCP
//!   tool, which an allowlist alone leaves in; and
//! - `--deny` refuses the same kinds of call, whatever tool they come by.
//!
//! **Not** `--sandbox read-only`, which the guide says is not enforced on Windows, nor plan mode, which a
//! user's word ends. It has no shell, so it cannot run `git diff`, as Claude's review can't. The user's own
//! hooks still run. Unverified with the real program.

/// Taken away by name, whatever the allowlist lets through.
const TAKEN: &str = "run_terminal_cmd,search_replace,write,Agent,CallMcpTool,GetMcpTools,FetchMcpResource,ListMcpResources";

/// Grok's arguments for a review whose first message is `ask` (its `[PROMPT]`).
pub fn args(ask: &str) -> Vec<String> {
    let mut out: Vec<String> = ["--tools", "read_file,grep,list_dir", "--disallowed-tools", TAKEN].map(String::from).into();
    for kind in ["Bash", "Edit", "Write", "MCPTool"] {
        out.extend(["--deny".into(), kind.into()]);
    }
    out.extend(["--no-subagents".into(), "--no-memory".into(), crate::agents::first_message(ask)]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_review_is_held_to_reading() {
        let a = super::args("Review it.");
        let after = |flag: &str| a.iter().zip(&a[1..]).filter(|(f, _)| *f == flag).map(|(_, v)| v.as_str()).collect::<Vec<_>>();
        assert_eq!(after("--tools"), ["read_file,grep,list_dir"]);
        for tool in ["run_terminal_cmd", "search_replace", "write", "Agent", "CallMcpTool"] {
            assert!(after("--disallowed-tools")[0].split(',').any(|t| t == tool), "{tool}");
        }
        assert_eq!(after("--deny"), ["Bash", "Edit", "Write", "MCPTool"]);
        assert_eq!(a.last().unwrap(), "Review it.");
        assert_eq!(super::args("update").last().unwrap(), "update ", "never a subcommand");
    }
}
