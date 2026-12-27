//! Claude Code (the Claude research, docs/research/2026-11-25-claude-sessions.md, "C"):
//!
//! - [`adapter`]: Claude as an [`crate::agents::Adapter`]: the seam every surface asks, delegating
//!   to the modules below;
//! - [`folder`]: the project-folder name Claude gives a working directory (C§2);
//! - [`pidfile`]: `sessions/<pid>.json`, parsed and accepted only for the tab's own process;
//! - [`link`]: the matcher, pure: what a tab's pid-file reads mean for its link;
//! - [`watch`]: one change notification on `sessions/`, reading only Kaava's Claude children's files;
//! - [`locate`]: a conversation's transcript, found by its id;
//! - [`records`]: its transcript's lines as neutral events (`agents::record`), for the neutral
//!   tailer (`agents::tail`); [`tail`] keeps the tailer's old names;
//! - [`tail`], [`spy`], [`spy_watch`]: the Spy (its plan, `docs/plans/2026-11-26-agent-spy-status-bar.md`):
//!   linked conversations' transcripts and subagents' meta files followed read-only, and what their
//!   agents are doing sent to the UI;
//! - [`worktree`]: isolated sessions, `claude --worktree <name>` (the one flag Kaava adds, for the
//!   user's own "New isolated session").
//!
//! **Claude's folder** ([`claude_dir`]) is `KAAVA_CLAUDE_CONFIG_DIR` in the supervisor's own
//! environment (tests), else `CLAUDE_CONFIG_DIR` from the tab's environment, else
//! `%USERPROFILE%\.claude`. A test (`state::guard::test_mode`) is refused the user's real one.

// Claude Code as an `agents::Adapter` (the adapters plan, Part A).
pub mod adapter;
// A Team Builder team's subagent files, written only as the user approved them ("Decided
// 2026-11-28"): the project's `.claude/agents/kaava/`.
pub mod agent_files;
pub mod brief;
// Build and test runs in the transcript (the Spy plan, Task 11).
pub mod cards;
pub mod checks;
// A project folder's conversations, for Kaava's own picker (the resume-ux lane).
pub mod conversations;
// The neutral clock and transcript window (moved to `agents`, Task A2), by their old paths.
pub use super::{clock, transcript};
pub mod folder;
pub mod link;
// The one Claude file Kaava may change, with the user's approval of the exact diff (the adapters
// plan, "Decided 2026-11-27"): a project's `.claude/settings.local.json`.
pub mod local_settings;
pub mod locate;
pub mod pidfile;
// Smart mode's drill-down: a tab's Agent calls, read once on request (the Chief of Staff plan, Part S).
pub mod spawns;
// The composer's receipts from the transcript (the controller plan, M1.2).
pub mod receipts;
// Claude's record parser (Task A2), read by the neutral tailer.
pub mod records;
pub mod resume;
pub mod review;
// Claude Code started inside a shell tab, found by its pid file and linked as a Claude tab's.
pub mod shell_claude;
// The Spy (the Spy plan, Tasks 2-4).
pub mod spy;
pub mod spy_watch;
pub mod tail;
// Agent teams, when the user runs them: read-only (the controller plan, M3.1).
pub mod teams;
// Its folder trust dialog on a tab's screen: the composer never types while it shows.
pub mod trust;
pub mod watch;
pub mod worktree;

use std::path::PathBuf;

use crate::environment::EnvVars;

/// Claude's folder for a tab whose environment is `tab_env` (see the module docs); `None` if there
/// is none to read, or it is the user's real one in a test.
pub fn claude_dir(tab_env: Option<&EnvVars>) -> Option<PathBuf> {
    let from_env = |name: &str| tab_env.and_then(|env| env.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| PathBuf::from(v)));
    let real = std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".claude"));
    let dir = std::env::var_os("KAAVA_CLAUDE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| from_env("CLAUDE_CONFIG_DIR").filter(|p| !p.as_os_str().is_empty()))
        .or_else(|| from_env("USERPROFILE").map(|home| home.join(".claude")))
        .or_else(|| real.clone())?;
    allowed(&dir, crate::state::guard::test_mode(), real.as_deref()).then_some(dir)
}

// The shared guard (`agents::guard_home`), by its old name here.
use super::guard_home as allowed;

/// The file name of `pid`'s pid file.
pub fn pid_file_name(pid: u32) -> String {
    format!("{pid}.json")
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, path::Path};

    use super::*;

    #[test]
    fn a_test_never_reads_the_real_claude_folder() {
        let real = Path::new(r"C:\Users\someone\.claude");
        for p in [r"C:\Users\someone\.claude", r"C:\USERS\SOMEONE\.CLAUDE\", r"C:\Users\someone\.claude\sessions", r"C:/Users/someone/.claude"] {
            assert!(!allowed(Path::new(p), true, Some(real)), "{p}");
            assert!(allowed(Path::new(p), false, Some(real)), "{p}: the user's own supervisor reads it");
        }
        for p in [r"C:\scratch\claude", r"C:\Users\someone\.claude-scratch"] {
            assert!(allowed(Path::new(p), true, Some(real)), "{p}");
        }
        assert!(!allowed(Path::new(r"C:\scratch\claude"), true, None), "no USERPROFILE: nothing is read");
    }

    #[test]
    fn the_tabs_claude_config_dir_comes_before_its_home() {
        // Under a test KAAVA_CLAUDE_CONFIG_DIR may be set by the run; only check what a tab's own
        // environment says when it is not.
        if std::env::var_os("KAAVA_CLAUDE_CONFIG_DIR").is_some() {
            return;
        }
        let env: EnvVars = vec![(OsString::from("USERPROFILE"), OsString::from(r"C:\scratch\home")), (OsString::from("claude_config_dir"), OsString::from(r"C:\scratch\cfg"))];
        assert_eq!(claude_dir(Some(&env)), Some(PathBuf::from(r"C:\scratch\cfg")));
        let env: EnvVars = vec![(OsString::from("USERPROFILE"), OsString::from(r"C:\scratch\home"))];
        assert_eq!(claude_dir(Some(&env)), Some(PathBuf::from(r"C:\scratch\home\.claude")));
    }
}
