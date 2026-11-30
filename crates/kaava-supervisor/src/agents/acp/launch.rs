//! **The only builder of an ACP agent's arguments** (the ACP plan's hard rules; AA6;
//! `tests/parity_agents.rs` holds it): a known agent starts as `[exe, …its ACP arguments]` (or
//! `[node, entry, …its ACP arguments]` for an npm package), a custom command as `[exe, …the user's
//! literal arguments]`. Nothing else is ever added: no model, no mode, no config, no session id.
//!
//! The arguments are pinned from the ACP registry (release `v2026.11.28-cb1ae67`; the ACP research
//! §2): to be confirmed per agent by the recording (H-A1).

/// Each known agent's ACP arguments, by its id in `known.rs`.
const ARGS: &[(&str, &[&str])] = &[
    ("opencode", &["acp"]),
    ("gemini", &["--acp"]),
    ("cursor", &["acp"]),
    ("goose", &["acp"]),
    ("copilot", &["--acp"]),
    ("qwen", &["--acp", "--experimental-skills"]),
    ("kimi", &["acp"]),
];

/// Known agent `id`'s ACP arguments (`None`: no such agent).
pub fn acp_args(id: &str) -> Option<Vec<String>> {
    ARGS.iter().find(|(k, _)| *k == id).map(|(_, a)| a.iter().map(|s| (*s).to_owned()).collect())
}

/// The ids that have arguments here (the table's own check).
pub fn ids() -> impl Iterator<Item = &'static str> {
    ARGS.iter().map(|(k, _)| *k)
}

/// The argv after the program: the resolved program's own leading arguments (`entry.js` for an npm
/// package), then the agent's ACP arguments.
pub fn argv(lead: Vec<String>, acp: Vec<String>) -> Vec<String> {
    lead.into_iter().chain(acp).collect()
}

/// A custom command's arguments: the user's, literally, one each.
pub fn custom_args(c: &kaava_ipc::ShellCommand) -> Vec<String> {
    c.args.clone()
}
