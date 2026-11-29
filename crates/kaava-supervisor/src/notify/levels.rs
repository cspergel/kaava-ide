//! Content levels (B2.3): what one push says at Minimal, Summary and Detailed. Built from
//! [`Facts`] only, so what a message can say is exactly what this type holds: the project's name,
//! the tab's chip, the state, the count and names of the files its agents edited, and its latest
//! test run's counts, and for a Needs you what it waits for and the tool's name (the ACP plan's
//! §2.7). **Nothing else exists here to send:** no prompt, reply, screen text, title, command or
//! path (a file's name keeps no folder).

use kaava_ipc::{PushLevel, TriggerKind};

use super::words;

/// What happened, for a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Trigger(TriggerKind),
    /// Send test.
    Test,
}

/// Everything a message may draw on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Facts {
    pub project: String,
    pub chip: Option<u32>,
    /// The files its agents edited (absolute paths; only their names are ever sent, at Detailed).
    pub files: Vec<String>,
    /// Its latest test run's counts, where the runner printed them: (passed, failed).
    pub tests: Option<(u32, u32)>,
    /// What its agent waits for (Claude's `waitingFor`, the Spy's), for a Needs you's words.
    pub waiting: Option<String>,
    /// The lead's tool now (the Spy's `ToolNow.name`), named only if [`kaava_ipc::push_tool_ok`].
    pub tool: Option<String>,
}

/// At most this many file names at Detailed.
pub const MAX_NAMES: usize = 5;

/// One message, at one level: what ntfy's and the webhook's bodies are made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub event: Event,
    pub level: PushLevel,
    /// "Kaava".
    pub title: &'static str,
    /// The whole line: "App · S02 Done", then the level's additions.
    pub text: String,
    pub project: String,
    /// "S02", if the desktop has a chip for it.
    pub tab: Option<String>,
    /// Summary and Detailed: how many files.
    pub files: Option<usize>,
    /// Summary and Detailed: (passed, failed).
    pub tests: Option<(u32, u32)>,
    /// Detailed: their names.
    pub names: Vec<String>,
}

/// Facts at `level`.
pub fn message(event: Event, facts: &Facts, level: PushLevel) -> Message {
    let mut text = match event {
        Event::Trigger(TriggerKind::NeedsYou) => words::needs_you(&facts.project, facts.chip, facts.waiting.as_deref(), facts.tool.as_deref()).0,
        Event::Trigger(kind) => words::minimal(&facts.project, facts.chip, kind),
        Event::Test => "Kaava · a test message: push works".to_owned(),
    };
    let more = level != PushLevel::Minimal && event != Event::Test;
    let files = more.then_some(facts.files.len());
    let tests = if more { facts.tests } else { None };
    if let Some(n) = files.filter(|n| *n > 0) {
        text.push_str(&format!(" · {n} {}", if n == 1 { "file" } else { "files" }));
    }
    if let Some((passed, failed)) = tests {
        text.push_str(&if failed > 0 { format!(" · Tests {failed} failed") } else { format!(" · Tests {passed} passed") });
    }
    let mut names = Vec::new();
    if level == PushLevel::Detailed && event != Event::Test {
        for f in &facts.files {
            let n = words::file_name(f);
            if !n.is_empty() && !names.contains(&n) {
                names.push(n);
            }
            if names.len() == MAX_NAMES {
                break;
            }
        }
        if !names.is_empty() {
            text.push_str(" · ");
            text.push_str(&names.join(", "));
            let rest = facts.files.len().saturating_sub(names.len());
            if rest > 0 {
                text.push_str(&format!(" +{rest} more"));
            }
        }
    }
    Message {
        event,
        level,
        title: "Kaava",
        text,
        project: facts.project.clone(),
        tab: facts.chip.map(|n| format!("S{n:02}")),
        files,
        tests,
        names,
    }
}

/// The facts a preview shows (B2.2): a Done in "App", tab 2, three files edited, 12 tests passed.
pub fn sample() -> Facts {
    Facts { project: "App".into(), chip: Some(2), files: vec![r"C:\Work\App\src\main.rs".into(), r"C:\Work\App\src\lib.rs".into(), r"C:\Work\App\README.md".into()], tests: Some((12, 0)), ..Facts::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DONE: Event = Event::Trigger(TriggerKind::Done);

    #[test]
    fn each_level_adds_only_its_own() {
        let f = sample();
        let m = message(DONE, &f, PushLevel::Minimal);
        assert_eq!((m.text.as_str(), m.files, m.tests, m.names.len()), ("App · S02 Done", None, None, 0));
        let s = message(DONE, &f, PushLevel::Summary);
        assert_eq!((s.text.as_str(), s.files, s.tests, s.names.len()), ("App · S02 Done · 3 files · Tests 12 passed", Some(3), Some((12, 0)), 0));
        let d = message(DONE, &f, PushLevel::Detailed);
        assert_eq!(d.text, "App · S02 Done · 3 files · Tests 12 passed · main.rs, lib.rs, README.md");
        assert_eq!(d.tab.as_deref(), Some("S02"));
    }

    #[test]
    fn counts_at_their_edges() {
        let mut f = Facts { project: "P".into(), chip: None, files: vec![r"C:\a\x.rs".into()], tests: Some((3, 1)), ..Facts::default() };
        assert_eq!(message(DONE, &f, PushLevel::Summary).text, "P · a tab Done · 1 file · Tests 1 failed");
        f.files.clear();
        f.tests = None;
        assert_eq!(message(DONE, &f, PushLevel::Detailed).text, "P · a tab Done", "no files, no tests: nothing added");
        f.files = (0..7).map(|i| format!(r"C:\p\f{i}.rs")).collect();
        let d = message(DONE, &f, PushLevel::Detailed);
        assert_eq!(d.names.len(), MAX_NAMES);
        assert!(d.text.ends_with("f4.rs +2 more"), "{}", d.text);
    }

    #[test]
    fn a_needs_you_names_the_tool_at_every_level_and_never_its_command() {
        let f = Facts { waiting: Some("permission prompt".into()), tool: Some("Bash".into()), ..sample() };
        let needs = Event::Trigger(TriggerKind::NeedsYou);
        assert_eq!(message(needs, &f, PushLevel::Minimal).text, "App · S02 needs you · Bash");
        assert!(message(needs, &f, PushLevel::Summary).text.starts_with("App · S02 needs you · Bash · 3 files"));
        assert_eq!(message(DONE, &f, PushLevel::Minimal).text, "App · S02 Done", "a Done names no tool");
        let bad = Facts { tool: Some("Bash pnpm test --filter api".into()), ..f };
        assert_eq!(message(needs, &bad, PushLevel::Minimal).text, "App · S02 needs you");
    }

    #[test]
    fn a_test_message_says_no_facts_at_any_level() {
        for level in [PushLevel::Minimal, PushLevel::Summary, PushLevel::Detailed] {
            let m = message(Event::Test, &sample(), level);
            assert_eq!((m.text.as_str(), m.files, m.tests, m.names.len()), ("Kaava · a test message: push works", None, None, 0));
        }
    }
}
