//! Codex CLI as an [`Adapter`] (the adapters plan, §2.3 and Task C1). Its tabs are `program:
//! shell` on the wire, with `agent: "codex"` (AP14).
//!
//! **What is built** (from Codex's public source, openai/codex `57b493a`; verify with H-P1):
//! `resolve` (npm's shim seen through, `KAAVA_CODEX_PATH`), `home` (`CODEX_HOME`), the phase rule
//! from the TUI's own title code, the link by rollout ([`super::watch`]), the rollout's records
//! ([`super::records`]), and Resume and Fork by id ([`super::resume`]).
//!
//! **What is not:** the Spy does not follow rollouts yet (`caps.transcript` false: the parser is
//! built, the Spy's hub is still Claude's), the composer (it needs H-P1 to show bracketed paste
//! and a settled phase), and isolated sessions ([`super::worktree`]).
//!
//! **The phase rule** ([`phase`]), from `tui/src/chatwidget/status_surfaces.rs` and
//! `tui/src/bottom_pane/title_setup.rs`, for Codex's default title (`["activity", "thread-name",
//! "project-name"]`, OSC 0):
//! - **Working** while the title starts with a spinner frame (`⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`, every 100 ms),
//!   alone or then a space (the separator after the spinner is one space), or `● ` then a frame
//!   (the microphone on). The spinner shows while a turn runs or MCP servers start, unless the
//!   user turned animations off.
//! - **Needs you** while the title starts with `[ ! ] Action Required` or its blink `[ . ] Action
//!   Required` (the TUI waits on the user: an approval, a question).
//! - **Idle** for any other title it set: no idle glyph, the spinner is simply left out.
//! - **Nothing said** (`None`) before any title.
//!
//! A user who reordered or removed the title's items (`tui.terminal_title`) gets a rule that may
//! read idle while Codex works: never a false Needs you. The cursor is not read: the source says
//! nothing of it.
//!
//! **Codex's own report comes first** ([`report_phase`]): Codex CLI 0.179 says its state itself
//! (OSC 7501, `state=working|blocked|done|idle:app=codex`, recorded H-P1 2026-12-20), whatever its
//! title shows, but for one: with a question of its own open it goes on reporting `working`, and only its
//! title says `[ ! ] Action Required` (recorded 2026-12-29, 0.180). Else the title rule is for an older
//! Codex, which sends no report.

use std::path::{Path, PathBuf};

use kaava_ipc::Program;

use crate::{
    agents::{Adapter, Caps, LeadWords, Launch, Phase, ResumeChecked, ResumeCtx, ResumeMode, ResumeRefused, UsageKind, WatchSet, link, tail::RecordParser, talk, typed},
    environment::EnvVars,
    signals::Facts,
};

/// Codex CLI.
pub struct Codex;

/// The one Codex adapter (the registry's).
pub static CODEX: Codex = Codex;

/// The title's spinner frames (`TERMINAL_TITLE_SPINNER_FRAMES`).
pub const SPINNER: [char; 10] = ['\u{280b}', '\u{2819}', '\u{2839}', '\u{2838}', '\u{283c}', '\u{2834}', '\u{2826}', '\u{2827}', '\u{2807}', '\u{280f}'];
/// The title while the TUI waits on the user (`TERMINAL_TITLE_ACTION_REQUIRED_PREFIX`, and its
/// `_HIDDEN` blink).
pub const ACTION_REQUIRED: [&str; 2] = ["[ ! ] Action Required", "[ . ] Action Required"];
/// The microphone's mark before the spinner (`format!("● {frame}")`).
const LISTENING: &str = "\u{25cf} ";

impl Adapter for Codex {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn label(&self) -> &'static str {
        "Codex CLI"
    }

    fn program(&self) -> Program {
        Program::Shell
    }

    fn caps(&self) -> Caps {
        Caps {
            link: true,
            transcript: false,
            children: false,
            edits: false,
            shell_calls: false,
            resume: true,
            fork: true,
            isolate: false,
            composer: false,
            usage: UsageKind::CodexLimits,
            lead: LeadWords::InOrder,
        }
    }

    fn resolve(&self, env: &EnvVars) -> Result<Launch, String> {
        let (exe, args, warning) = super::codex_program(env, std::env::var_os("KAAVA_CODEX_PATH"))?;
        Ok(Launch { exe, args, warning })
    }

    fn home(&self, env: Option<&EnvVars>) -> Option<PathBuf> {
        super::codex_home(env)
    }

    fn phase(&self, facts: &Facts) -> Option<Phase> {
        let titled = phase(facts.title.as_deref());
        match facts.agent.as_ref().filter(|r| r.app == "codex").and_then(report_phase) {
            Some(Phase::Working) if titled == Some(Phase::NeedsYou) => titled,
            said => said.or(titled),
        }
    }

    fn transcript(&self, home: &Path, conv: &str, _cwd: Option<&str>) -> Option<PathBuf> {
        super::rollout::find(home, conv).filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
    }

    fn records(&self, _conv: &str) -> Option<Box<dyn RecordParser>> {
        Some(Box::new(super::records::CodexRecords::new()))
    }

    fn linker(&self, report: link::Report, at_prompt: link::AtPrompt) -> Option<Box<dyn link::Linker>> {
        Some(Box::new(super::watch::new(report, at_prompt)))
    }

    /// The rollout's own day folder (a rollout has no children's files).
    fn watch_set(&self, _home: &Path, _conv: &str, transcript: &Path) -> WatchSet {
        WatchSet { folder: transcript.parent().map(Path::to_path_buf), children: None }
    }

    fn resume_args(&self, mode: ResumeMode, conv: &str) -> Option<Vec<String>> {
        super::resume::args(mode, conv)
    }

    fn resume_check(&self, home: &Path, conv: Option<&str>, ctx: &ResumeCtx<'_>) -> Result<ResumeChecked, ResumeRefused> {
        super::resume::check(home, conv, ctx.link_cwd, ctx.start_cwd, ctx.held)
    }

    fn isolate_args(&self, name: &str) -> Option<Vec<String>> {
        super::worktree::args(name)
    }

    fn review_args(&self, ask: &str) -> Option<Vec<String>> {
        Some(super::review::args(ask))
    }

    fn task_args(&self, ask: &str) -> Option<Vec<String>> {
        Some(vec![crate::agents::first_message(ask)])
    }

    /// Its `-m <MODEL>` (`--model`; openai/codex's `shared_options.rs`).
    fn model_args(&self, model: &str) -> Option<Vec<String>> {
        Some(vec!["-m".into(), model.into()])
    }

    fn process(&self) -> Option<&'static str> {
        Some("codex.exe")
    }

    fn resumes(&self, args: &[String]) -> Option<typed::Resumes> {
        let wants = super::typed::wants(args);
        (wants != super::typed::Wants::New).then(|| -> typed::Resumes { Box::new(move |home, cwd, since, taken| super::typed::find(home, &wants, cwd, since, taken)) })
    }

    fn talk(&self) -> Option<talk::Kind> {
        Some(talk::Kind::Codex)
    }
}

/// The phase Codex's own report says: `working` Working, `blocked` (an approval, a question, the
/// folder's trust) Needs you, `done` and `idle` Idle; a state this build does not know says nothing.
pub fn report_phase(r: &kaava_ipc::AgentReport) -> Option<Phase> {
    match r.state.as_str() {
        "working" => Some(Phase::Working),
        "blocked" => Some(Phase::NeedsYou),
        "done" | "idle" | "error" => Some(Phase::Idle),
        _ => None,
    }
}

/// The phase Codex's title says (see the module docs).
pub fn phase(title: Option<&str>) -> Option<Phase> {
    let title = title?;
    if ACTION_REQUIRED.iter().any(|p| title.starts_with(p)) {
        return Some(Phase::NeedsYou);
    }
    let rest = title.strip_prefix(LISTENING).unwrap_or(title);
    let mut chars = rest.chars();
    let spinning = chars.next().is_some_and(|c| SPINNER.contains(&c)) && (chars.as_str().is_empty() || chars.as_str().starts_with(' '));
    Some(if spinning { Phase::Working } else { Phase::Idle })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents;

    #[test]
    fn the_title_rule_reads_the_tuis_own_forms() {
        for f in SPINNER {
            assert_eq!(phase(Some(&format!("{f} fix-lint | shop"))), Some(Phase::Working), "{f}");
        }
        assert_eq!(phase(Some("\u{280b}")), Some(Phase::Working), "the spinner alone");
        assert_eq!(phase(Some("\u{25cf} \u{2839} shop")), Some(Phase::Working), "the microphone on");
        assert_eq!(phase(Some("\u{25cf} shop")), Some(Phase::Idle), "the microphone alone is no turn");
        assert_eq!(phase(Some("[ ! ] Action Required | shop")), Some(Phase::NeedsYou));
        assert_eq!(phase(Some("[ . ] Action Required | shop")), Some(Phase::NeedsYou), "its blink");
        assert_eq!(phase(Some("fix-lint | shop")), Some(Phase::Idle));
        assert_eq!(phase(Some("\u{2810} build")), Some(Phase::Idle), "a braille glyph Codex never spins is no spinner");
        assert_eq!(phase(Some("\u{280b}shop")), Some(Phase::Idle), "a spinner needs its space");
        assert_eq!(phase(None), None);
    }

    #[test]
    fn codex_is_in_the_registry_as_a_shell_on_the_wire() {
        assert_eq!(agents::adapter("codex").map(|a| a.label()), Some("Codex CLI"));
        assert!(agents::for_program(Program::Shell).is_none(), "a shell is still no agent's");
        assert_eq!(agents::wire_agent(&CODEX).as_deref(), Some("codex"));
        assert_eq!(agents::wire_agent(&crate::agents::claude::adapter::CLAUDE), None, "Claude is said by its program");
        let mut info = kaava_ipc::SessionInfo { session_id: 1, title: "S01".into(), program: Program::Shell, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: Some("codex".into()) };
        let f = Facts { title: Some("\u{280b} shop".into()), cursor_hidden: false, progress: None, agent: None };
        assert_eq!(agents::phase_of(&info, &f), Some(Phase::Working));
        info.agent = None;
        assert_eq!(agents::phase_of(&info, &f), None, "the same title in a shell says nothing");
        // Codex typed in a shell says what it is itself.
        let said = |state: &str| Facts { agent: Some(kaava_ipc::AgentReport { app: "codex".into(), state: state.into(), kind: None }), ..f.clone() };
        assert_eq!(agents::phase_of(&info, &said("blocked")), Some(Phase::NeedsYou), "its report, not its spinner");
        assert_eq!(agents::phase_of(&info, &said("done")), Some(Phase::Idle));
        let other = Facts { agent: Some(kaava_ipc::AgentReport { app: "other".into(), state: "working".into(), kind: None }), ..f.clone() };
        assert_eq!(agents::phase_of(&info, &other), None, "an app no adapter knows is no agent");
    }

    #[test]
    fn codexs_own_report_comes_before_its_title() {
        let f = |state: Option<&str>, title: &str| Facts { title: Some(title.into()), cursor_hidden: false, progress: None, agent: state.map(|s| kaava_ipc::AgentReport { app: "codex".into(), state: s.into(), kind: None }) };
        assert_eq!(CODEX.phase(&f(Some("working"), "fix | shop")), Some(Phase::Working));
        assert_eq!(CODEX.phase(&f(Some("working"), "[ ! ] Action Required | fix | shop")), Some(Phase::NeedsYou), "a question of its own");
        assert_eq!(CODEX.phase(&f(Some("blocked"), "\u{280b} fix | shop")), Some(Phase::NeedsYou));
        assert_eq!(CODEX.phase(&f(Some("done"), "\u{280b} fix | shop")), Some(Phase::Idle));
        assert_eq!(CODEX.phase(&f(Some("idle"), "[ ! ] Action Required | shop")), Some(Phase::Idle));
        assert_eq!(CODEX.phase(&f(Some("thinking"), "\u{280b} fix | shop")), Some(Phase::Working), "a state not known: the title's");
        assert_eq!(CODEX.phase(&f(None, "[ ! ] Action Required | shop")), Some(Phase::NeedsYou), "an older Codex: the title's");
    }

    #[test]
    fn codexs_caps_are_what_is_built() {
        let c = CODEX.caps();
        assert!(c.link && c.resume && c.fork);
        assert!(!c.transcript && !c.children && !c.edits && !c.composer && !c.isolate, "{c:?}");
        assert_eq!(CODEX.isolate_args("kaava-s01-x"), None);
    }
}
