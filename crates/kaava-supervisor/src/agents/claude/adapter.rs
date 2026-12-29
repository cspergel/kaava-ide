//! Claude Code as an [`Adapter`] (the adapters plan, §2.2 and Part A): every method delegates to
//! the module that has done it since Phase 1, so nothing a Claude user sees changes (AP2).
//!
//! - `resolve`: `programs::claude_program` (`KAAVA_CLAUDE_PATH`, the npm `claude.cmd`
//!   shim seen through to the `claude.exe` it wraps, so no `cmd.exe` sits under ConPTY);
//! - `home`: [`super::claude_dir`];
//! - `phase`: [`phase`], Claude's title and cursor rule (the signals research,
//!   `docs/research/2026-11-24-claude-terminal-signals.md`), moved here from `timeline::capture`.

use std::path::{Path, PathBuf};

use kaava_ipc::Program;

use crate::{
    agents::{Adapter, Caps, LeadWords, Launch, Phase, ResumeChecked, ResumeCtx, ResumeMode, ResumeRefused, UsageKind, WatchSet, link, tail::RecordParser},
    environment::EnvVars,
    signals::Facts,
};

/// Claude Code.
pub struct Claude;

/// The one Claude adapter (the registry's).
pub static CLAUDE: Claude = Claude;

impl Adapter for Claude {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn label(&self) -> &'static str {
        "Claude Code"
    }

    fn program(&self) -> Program {
        Program::Claude
    }

    fn caps(&self) -> Caps {
        Caps {
            link: true,
            transcript: true,
            children: true,
            edits: true,
            shell_calls: true,
            resume: true,
            fork: true,
            isolate: true,
            composer: true,
            usage: UsageKind::TranscriptAndStatusline,
            lead: LeadWords::Subagents,
        }
    }

    fn resolve(&self, env: &EnvVars) -> Result<Launch, String> {
        let (exe, warning) = crate::programs::claude_program(env, std::env::var_os("KAAVA_CLAUDE_PATH"))?;
        Ok(Launch { exe, args: Vec::new(), warning })
    }

    fn home(&self, env: Option<&EnvVars>) -> Option<PathBuf> {
        super::claude_dir(env)
    }

    fn phase(&self, facts: &Facts) -> Option<Phase> {
        phase(facts.title.as_deref(), facts.cursor_hidden)
    }

    fn transcript(&self, home: &Path, conv: &str, cwd: Option<&str>) -> Option<PathBuf> {
        super::locate::transcript(home, conv, cwd)
    }

    fn records(&self, conv: &str) -> Option<Box<dyn RecordParser>> {
        Some(Box::new(super::records::ClaudeRecords::new(conv)))
    }

    fn linker(&self, report: link::Report, at_prompt: link::AtPrompt) -> Option<Box<dyn link::Linker>> {
        Some(Box::new(super::watch::PidWatch::new(report, at_prompt)))
    }

    /// The transcript's project folder (`projects/<folder>/`, watched whole: never a handle inside
    /// the conversation's own `<id>/`, which Claude moves on a worktree's exit), and the
    /// conversation's `<id>/subagents/` in it.
    fn watch_set(&self, _home: &Path, conv: &str, transcript: &Path) -> WatchSet {
        let folder = transcript.parent().map(Path::to_path_buf);
        let children = folder.as_ref().map(|f| f.join(conv).join("subagents"));
        WatchSet { folder, children }
    }

    fn resume_args(&self, mode: ResumeMode, conv: &str) -> Option<Vec<String>> {
        Some(super::resume::args(mode, conv))
    }

    fn resume_check(&self, home: &Path, conv: Option<&str>, ctx: &ResumeCtx<'_>) -> Result<ResumeChecked, ResumeRefused> {
        super::resume::check(home, conv, ctx.link_cwd, ctx.start_cwd, ctx.alive)
    }

    fn isolate_args(&self, name: &str) -> Option<Vec<String>> {
        Some(super::worktree::args(name))
    }

    fn review_args(&self, ask: &str) -> Option<Vec<String>> {
        Some(super::review::args(ask))
    }

    fn task_args(&self, ask: &str) -> Option<Vec<String>> {
        Some(vec![crate::agents::first_message(ask)])
    }

    /// Its `--model <model>` (`claude --help`): over what the environment or the settings say.
    fn model_args(&self, model: &str) -> Option<Vec<String>> {
        Some(vec!["--model".into(), model.into()])
    }
}

/// The phase settled signals say: working while the title starts with a spinner glyph (anything
/// but a letter, a digit, a space or `✳`, then a space); otherwise waiting on the user while the
/// cursor is hidden; otherwise idle. `None` when nothing was said yet (never a guess).
pub fn phase(title: Option<&str>, cursor_hidden: bool) -> Option<Phase> {
    let title = title?;
    let mut chars = title.chars();
    let spinner = chars.next().is_some_and(|g| !g.is_alphanumeric() && !g.is_whitespace() && g != '\u{2733}') && chars.as_str().starts_with(' ');
    Some(if spinner {
        Phase::Working
    } else if cursor_hidden {
        Phase::NeedsYou
    } else {
        Phase::Idle
    })
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, fs, path::Path};

    use super::*;

    // Moved from `timeline::capture` with the rule (the adapters plan, Task A1).
    #[test]
    fn the_phase_is_read_as_the_desktop_reads_it() {
        assert_eq!(phase(Some("\u{2810} Fix the lint"), true), Some(Phase::Working));
        assert_eq!(phase(Some("\u{25d0} Fix"), false), Some(Phase::Working));
        assert_eq!(phase(Some("\u{2733} Fix the lint"), false), Some(Phase::Idle));
        assert_eq!(phase(Some("\u{2733} Fix the lint"), true), Some(Phase::NeedsYou));
        assert_eq!(phase(Some("Claude Code"), false), Some(Phase::Idle), "a letter is no spinner");
        assert_eq!(phase(Some("\u{25d0}Fix"), false), Some(Phase::Idle), "a spinner needs its space");
        assert_eq!(phase(None, true), None, "nothing said: no guess");
    }

    fn facts(title: Option<&str>, cursor_hidden: bool) -> Facts {
        Facts { title: title.map(str::to_owned), cursor_hidden, progress: None, agent: None }
    }

    /// The registry: Claude's tabs get Claude's rule through the seam; a shell gets none, so a
    /// shell whose title starts with a glyph and a space (`⠐ build`, a prompt theme's) is never
    /// Working, and one with its cursor hidden (a pager, a progress bar) never Needs you.
    #[test]
    fn a_claude_tab_gets_claudes_rule_and_a_shell_none() {
        use crate::agents;
        assert_eq!(agents::for_program(Program::Claude).map(|a| a.id()), Some("claude"));
        assert!(agents::for_program(Program::Shell).is_none());
        assert_eq!(agents::adapter("claude").map(|a| a.label()), Some("Claude Code"));
        // Part A had no second adapter (`is_none` here); Part C's Codex is a shell on the wire.
        assert!(agents::adapter("codex").is_some_and(|a| a.program() == Program::Shell), "the second adapter is never a Claude tab's");
        for (title, hidden, claude) in [
            (Some("\u{2810} build"), false, Some(Phase::Working)),
            (Some("\u{2733} idle"), true, Some(Phase::NeedsYou)),
            (Some("PS C:\\work"), false, Some(Phase::Idle)),
            (None, true, None),
        ] {
            let f = facts(title, hidden);
            assert_eq!(agents::phase(Program::Claude, &f), claude, "{title:?} {hidden}");
            assert_eq!(agents::phase(Program::Shell, &f), None, "a shell: {title:?} {hidden}");
        }
    }

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }

    /// `resolve` through the seam: the npm shim is seen through to the exe it wraps (never the
    /// `.cmd`), with no argument; nothing found is the error `spawn_spec` reports.
    #[test]
    fn resolve_sees_through_the_npm_shim_and_adds_no_argument() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.cmd"));
        let native = npm.path().join("node_modules").join("@anthropic-ai").join("claude-code").join("bin").join("claude.exe");
        let env: EnvVars = vec![(OsString::from("PATH"), npm.path().as_os_str().to_os_string())];
        // A process-wide KAAVA_CLAUDE_PATH (a run's own) would win over PATH: nothing to check then.
        if std::env::var_os("KAAVA_CLAUDE_PATH").is_some_and(|v| !v.is_empty()) {
            return;
        }
        let err = CLAUDE.resolve(&env).unwrap_err();
        assert!(err.contains("not found"), "a shim without its exe is no Claude: {err}");
        touch(&native);
        assert_eq!(CLAUDE.resolve(&env), Ok(Launch { exe: native, args: Vec::new(), warning: None }));
    }

    /// `records` through the seam is Claude's parser: a tail made with it reads a fixture exactly
    /// as `Tail::new` does (the events, the edits, the prompts), and only its own conversation's.
    #[test]
    fn the_seams_parser_reads_as_claudes_tail_does() {
        use crate::agents::tail::Tail;
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions/worktree-subagent-compact-relocated.jsonl");
        let g = "12defb8e-6b59-489a-a48b-d928938494d6";
        let mut a = Tail::with_parser(fixture.clone(), CLAUDE.records(g).unwrap());
        let mut b = Tail::new(fixture.clone(), g);
        let (a, b) = (a.read().unwrap(), b.read().unwrap());
        assert!(!a.events.is_empty() && !a.edits.is_empty());
        assert_eq!((a.events, a.edits, a.prompts), (b.events, b.edits, b.prompts));
        let mut other = Tail::with_parser(fixture, CLAUDE.records("475f712f-ca6b-429a-b5e9-acf779222fa9").unwrap());
        assert!(other.read().unwrap().events.is_empty(), "another conversation's records are never events");
    }

    /// `transcript` through the seam finds a conversation's file in its project folder by its id,
    /// and nothing for an id with no file.
    #[test]
    fn the_seams_transcript_is_found_by_its_id() {
        let home = tempfile::tempdir().unwrap();
        let (cwd, id) = (r"C:\work\shop", "475f712f-ca6b-429a-b5e9-acf779222fa9");
        let want = home.path().join("projects").join(super::super::folder::encode(cwd)).join(format!("{id}.jsonl"));
        touch(&want);
        fs::write(&want, format!("{{\"sessionId\":\"{id}\",\"cwd\":\"C:\\\\work\\\\shop\"}}\n")).unwrap();
        assert_eq!(CLAUDE.transcript(home.path(), id, Some(cwd)), Some(want));
        assert_eq!(CLAUDE.transcript(home.path(), "2488c0af-87b6-4c99-9c91-69d76b18fc88", Some(cwd)), None);
    }

    /// What the Spy may read: the transcript's project folder, and the conversation's own
    /// `subagents/` in it (never a folder of another conversation's).
    #[test]
    fn the_watch_set_is_the_project_folder_and_the_conversations_subagents() {
        let home = Path::new(r"C:\scratch\claude");
        let t = home.join(r"projects\C--work\c1.jsonl");
        let w = CLAUDE.watch_set(home, "c1", &t);
        assert_eq!(w.folder.as_deref(), Some(home.join(r"projects\C--work").as_path()));
        assert_eq!(w.children.as_deref(), Some(home.join(r"projects\C--work\c1\subagents").as_path()));
        assert_ne!(CLAUDE.watch_set(home, "c2", &t).children, w.children, "another conversation's children");
    }

    /// The seam's flags are exactly the ones `resume.rs` and `worktree.rs` build (E13, X7).
    #[test]
    fn the_seams_resume_and_isolate_flags_are_exactly_claudes() {
        let id = "475f712f-ca6b-429a-b5e9-acf779222fa9";
        let argv = |m| CLAUDE.resume_args(m, id).unwrap();
        assert_eq!(argv(ResumeMode::Resume), ["--resume", id]);
        assert_eq!(argv(ResumeMode::Fork), ["--resume", id, "--fork-session"]);
        assert_eq!(argv(ResumeMode::Choose), ["--resume"]);
        assert_eq!(CLAUDE.isolate_args("kaava-s03-fix").unwrap(), ["--worktree", "kaava-s03-fix"]);
    }

    #[test]
    fn claudes_caps_are_everything_built_for_it() {
        let c = CLAUDE.caps();
        assert!(c.link && c.transcript && c.children && c.edits && c.shell_calls && c.resume && c.fork && c.isolate && c.composer);
        assert_eq!((c.usage, c.lead), (UsageKind::TranscriptAndStatusline, LeadWords::Subagents));
    }
}
