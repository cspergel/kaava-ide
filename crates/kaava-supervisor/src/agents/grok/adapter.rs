//! Grok as an [`Adapter`]. Its tabs are `program: shell` on the wire, with `agent: "grok"` (AP14).
//!
//! **What is not built**, and why:
//! - `transcript`, `children`, `edits`, `shell_calls`: the Spy's hub reads only Claude's files (as for Codex).
//!   What Grok's transcript says is read by `agents::calls` (the call now), the phone's chat and the last
//!   answer. It names no subagent's file, and its shell and edit calls' fields are unverified.
//! - `isolate`: its `-w` keeps the copy in Grok's own folder, where Kaava's binder does not look. A task in
//!   its own copy is made by Kaava instead, and works.
//! - `composer`: that it takes a paste whole, and that its phase settles as the composer needs, is unverified.
//! - `usage`: its files hold tokens, not its plan's limits.
//!
//! **The phase rule**, by what Grok says itself first:
//! - its own report (OSC 7501), by the words of the program status protocol, as Codex's. By its guide it sends
//!   it where the terminal answers the support query, which Kaava does (`vt::STATUS_REPLY`), or with
//!   `program_status = "on"` in its settings. On Windows 2.0.31 was seen to send no query (2026-12-29), so in
//!   practice only that setting turns it on. It is the user's: `GROK_CONFIG` cannot set it, and Kaava edits no
//!   agent's settings. Not seen from a real Grok yet;
//! - its title, by default `action-required`, `spinner`, `activity`, `session-name`, `grok`, those that apply,
//!   ` - ` between them (recorded 2026-12-29, 2.0.31 in a Kaava tab: `/ - Thinking - Fix the cart - grok`, the
//!   spinner one of `- \ | /`; a braille one, as other terminals may get, is taken too). **Needs you** when it
//!   holds "Action required" (the guide's words; not recorded), or what it does is [`ASKS`] (it asked a
//!   question: recorded); **working** when it starts with a spinner; **idle** only when it ends with the item
//!   `grok` and starts with a letter or a digit; anything else says nothing (a user can change or turn off the
//!   title);
//! - at its start, whether to trust the folder is asked under the bare title `grok` with the cursor hidden
//!   (recorded); at its prompt the cursor shows. With any other title the cursor says nothing.
//!
//! **Known limit**: without its report, a Grok that waits for a tool to be allowed reads as working. Its title
//! goes on as `- - Running Write … - grok`, with no "Action required", and its cursor shows as it does while
//! it works (both recorded 2026-12-29, `--permission-mode default`).

use std::path::{Path, PathBuf};

use kaava_ipc::Program;

use crate::{
    agents::{Adapter, Caps, Launch, LeadWords, Phase, ResumeChecked, ResumeCtx, ResumeMode, ResumeRefused, UsageKind, WatchSet, link, record, tail::RecordParser, talk, typed},
    environment::EnvVars,
    signals::Facts,
};

pub struct Grok;

/// The one Grok adapter (the registry's).
pub static GROK: Grok = Grok;

impl Adapter for Grok {
    fn id(&self) -> &'static str {
        "grok"
    }

    fn label(&self) -> &'static str {
        "Grok"
    }

    fn program(&self) -> Program {
        Program::Shell
    }

    fn caps(&self) -> Caps {
        Caps { link: true, transcript: false, children: false, edits: false, shell_calls: false, resume: true, fork: true, isolate: false, composer: false, usage: UsageKind::None, lead: LeadWords::InOrder }
    }

    fn resolve(&self, env: &EnvVars) -> Result<Launch, String> {
        let real = std::env::var_os("USERPROFILE");
        let (exe, warning) = super::grok_program(env, std::env::var_os("KAAVA_GROK_PATH"), real.as_deref(), crate::state::guard::test_mode())?;
        Ok(Launch { exe, args: Vec::new(), warning })
    }

    fn home(&self, env: Option<&EnvVars>) -> Option<PathBuf> {
        super::grok_home(env)
    }

    fn phase(&self, facts: &Facts) -> Option<Phase> {
        facts.agent.as_ref().filter(|r| r.app == "grok").and_then(crate::agents::codex::adapter::report_phase).or_else(|| {
            let title = facts.title.as_deref()?;
            if title == "grok" && facts.cursor_hidden { Some(Phase::NeedsYou) } else { phase(title) }
        })
    }

    fn transcript(&self, home: &Path, conv: &str, _cwd: Option<&str>) -> Option<PathBuf> {
        super::transcript(home, conv)
    }

    fn records(&self, _conv: &str) -> Option<Box<dyn RecordParser>> {
        Some(Box::new(super::records::GrokRecords::default()))
    }

    fn linker(&self, report: link::Report, at_prompt: link::AtPrompt) -> Option<Box<dyn link::Linker>> {
        Some(Box::new(super::sessions::watch(report, at_prompt)))
    }

    fn watch_set(&self, _home: &Path, _conv: &str, transcript: &Path) -> WatchSet {
        WatchSet { folder: transcript.parent().map(Path::to_path_buf), children: None }
    }

    fn resume_args(&self, mode: ResumeMode, conv: &str) -> Option<Vec<String>> {
        super::resume::args(mode, conv)
    }

    fn resume_check(&self, home: &Path, conv: Option<&str>, ctx: &ResumeCtx<'_>) -> Result<ResumeChecked, ResumeRefused> {
        super::resume::check(home, conv, ctx.link_cwd, ctx.start_cwd, ctx.held)
    }

    fn isolate_args(&self, _name: &str) -> Option<Vec<String>> {
        None
    }

    fn review_args(&self, ask: &str) -> Option<Vec<String>> {
        Some(super::review::args(ask))
    }

    fn task_args(&self, ask: &str) -> Option<Vec<String>> {
        Some(vec![crate::agents::first_message(ask)])
    }

    /// Its `-m, --model <MODEL>` (`grok --help`, 2.0.31).
    fn model_args(&self, model: &str) -> Option<Vec<String>> {
        Some(vec!["--model".into(), model.into()])
    }

    fn process(&self) -> Option<&'static str> {
        Some("grok.exe")
    }

    /// The first: its background service is a `grok.exe` too, started by it.
    fn running(&self, shell: (u32, u64)) -> Option<typed::Running> {
        typed::running(shell, self.process()?, typed::Which::First)
    }

    fn titled(&self, title: &str) -> bool {
        phase(title).is_some()
    }

    fn resumes(&self, args: &[String]) -> Option<typed::Resumes> {
        let wants = super::typed::wants(args);
        (wants != super::typed::Wants::New).then(|| -> typed::Resumes { Box::new(move |home, cwd, since, taken| super::typed::find(home, &wants, cwd, since, taken)) })
    }

    fn model(&self, home: &Path, conv: &str) -> Option<record::Model> {
        super::model(home, conv)
    }

    fn talk(&self) -> Option<talk::Kind> {
        Some(talk::Kind::Grok)
    }
}

/// What Grok's title says it does while a question of its waits: `Waiting for answers: Keep digits?…`.
const ASKS: &str = "Waiting for answers";

/// `title` after its spinner, if it starts with one.
fn spun(title: &str) -> Option<&str> {
    let mut chars = title.chars();
    let first = chars.next()?;
    let rest = chars.as_str();
    match first {
        '\u{2801}'..='\u{28ff}' if rest.is_empty() => Some(rest),
        '\u{2801}'..='\u{28ff}' => rest.strip_prefix(" - ").or_else(|| rest.strip_prefix(' ')),
        // Plain characters: only in the whole of its own form.
        '-' | '\\' | '|' | '/' if ends(title) => rest.strip_prefix(" - "),
        _ => None,
    }
}

/// `title` ends with the item `grok`.
fn ends(title: &str) -> bool {
    title.to_lowercase().strip_suffix("grok").is_some_and(|rest| rest.is_empty() || rest.ends_with(' '))
}

/// The phase Grok's title says (see the module docs).
pub fn phase(title: &str) -> Option<Phase> {
    let title = title.trim();
    if title.to_lowercase().contains("action required") {
        return Some(Phase::NeedsYou);
    }
    if let Some(does) = spun(title) {
        return Some(if does.starts_with(ASKS) { Phase::NeedsYou } else { Phase::Working });
    }
    (ends(title) && title.starts_with(char::is_alphanumeric)).then_some(Phase::Idle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents;

    #[test]
    fn its_title_says_only_what_it_surely_says() {
        for (title, is) in [
            ("grok", Some(Phase::Idle)),
            ("Fix the cart - grok", Some(Phase::Idle)),
            ("\u{280b} Thinking - Fix the cart - grok", Some(Phase::Working)),
            ("\u{28ff}", Some(Phase::Working)),
            ("Action required - Fix the cart - grok", Some(Phase::NeedsYou)),
            ("\u{280b} Action Required", Some(Phase::NeedsYou)),
            // As recorded.
            ("/ - Waiting for response\u{2026} - grok", Some(Phase::Working)),
            ("- - Thinking - Fix the cart - grok", Some(Phase::Working)),
            ("\\ - Run the tests\u{2026} - Fix the cart - grok", Some(Phase::Working)),
            ("| - Waiting for answers: Keep digits?\u{2026} - Fix the cart - grok", Some(Phase::NeedsYou)),
            ("\u{280b} Waiting for answers: Keep digits?\u{2026} - grok", Some(Phase::NeedsYou)),
            // A session of that name is not a question, nor is a path or a list its spinner.
            ("Waiting for answers - grok", Some(Phase::Idle)),
            ("- Fix the cart", None),
            ("/ - usr", None),
            // Another glyph may be a spinner's frame not known: not idle.
            ("\u{25d0} Fix the cart - grok", None),
            ("\u{280b}grok-notes", None),
            (r"C:\Work\grok", None),
            ("Windows PowerShell", None),
            ("", None),
        ] {
            assert_eq!(phase(title), is, "{title:?}");
            assert_eq!(GROK.titled(title), is.is_some(), "{title:?}");
        }
    }

    #[test]
    fn the_cursor_speaks_only_at_its_start() {
        let f = |title: &str, cursor_hidden| Facts { title: Some(title.into()), cursor_hidden, progress: None, agent: None };
        assert_eq!(GROK.phase(&f("grok", true)), Some(Phase::NeedsYou), "it asks whether to trust the folder");
        assert_eq!(GROK.phase(&f("grok", false)), Some(Phase::Idle));
        assert_eq!(GROK.phase(&f("Fix the cart - grok", true)), Some(Phase::Idle));
        assert_eq!(GROK.phase(&f("/ - Thinking - grok", true)), Some(Phase::Working));
    }

    #[test]
    fn its_own_report_comes_first_and_seen_ones_say_what_the_title_does() {
        let f = |app: &str, state: &str, title: &str| Facts { title: Some(title.into()), cursor_hidden: false, progress: None, agent: Some(kaava_ipc::AgentReport { app: app.into(), state: state.into(), kind: None }) };
        assert_eq!(GROK.phase(&f("grok", "blocked", "\u{280b} x")), Some(Phase::NeedsYou));
        assert_eq!(GROK.phase(&f("grok", "a-new-word", "\u{280b} x")), Some(Phase::Working), "a word not known: its title's");
        assert_eq!(GROK.phase(&f("codex", "blocked", "\u{280b} x")), Some(Phase::Working), "another's report");
        for (title, state) in [(Some("\u{280b} x"), "working"), (Some("Action required"), "blocked"), (Some("grok"), "idle"), (Some("?"), "unknown"), (None, "unknown")] {
            let r = agents::seen_report(&GROK, title);
            assert_eq!((r.app.as_str(), r.state.as_str(), r.kind.as_deref()), ("grok", state, Some(kaava_ipc::AGENT_SEEN)));
        }
    }

    #[test]
    fn its_caps_are_what_is_built() {
        let c = GROK.caps();
        assert!(c.link && c.resume && c.fork);
        assert!(!c.transcript && !c.children && !c.edits && !c.shell_calls && !c.composer && !c.isolate, "{c:?}");
        assert_eq!(GROK.isolate_args("kaava-s01-x"), None);
        assert_eq!(agents::wire_agent(&GROK).as_deref(), Some("grok"));
        let wire = agents::wire_list().into_iter().find(|a| a.id == "grok").unwrap();
        assert!(wire.caps.review && wire.caps.task);
    }
}
