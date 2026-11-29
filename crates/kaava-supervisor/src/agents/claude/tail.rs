//! The Spy's transcript tailer for Claude (the Spy plan, Task 2; C§3), under the names it has had
//! since then. Since the adapters plan's Task A2 it is three pieces, each re-exported here so that
//! every `agents::claude::tail::…` path still holds:
//!
//! - the neutral tailer, [`crate::agents::tail`] ([`Tail`]: read, then close; split on `\n` only;
//!   a torn line held; a file read again from its start when it shrank or is another file; the
//!   first read of a big file capped at [`FIRST_READ_MAX`]);
//! - the neutral records, [`crate::agents::record`] ([`Event`], [`FileEdit`], [`Prompt`],
//!   [`Batch`]);
//! - Claude's parser, [`super::records`] ([`NEEDLES`], [`wanted`], [`events`], …), which
//!   `Tail::new` gives a tail.

pub use crate::agents::{
    record::{AgentCall, Batch, Event, FileEdit, Prompt, TARGET_CAP, Todos, cap_line, prompt_hash},
    tail::{FIRST_READ_MAX, LINE_MAX, Look, Tail, open_shared},
};
pub use super::records::{EDIT_TOOLS, NEEDLES, PROMPT_NEEDLES, events, file_edits, parse_record, prompts, runs, wanted};

// What the tests below name from the file they were written in.
#[cfg(test)]
use {super::clock, std::path::Path};

#[cfg(test)]
mod tests {
    use super::*;

    const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
    }

    /// What Claude does to its files while one is open here: appends to it, renames another over it,
    /// moves it, deletes it. None of it fails.
    #[test]
    fn a_shared_open_never_stops_a_rename_or_a_delete() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let (p, q, tmp) = (dir.path().join("t.jsonl"), dir.path().join("moved.jsonl"), dir.path().join("t.tmp"));
        std::fs::write(&p, b"one\n").unwrap();
        let held = open_shared(&p).unwrap();
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"two\n").expect("an append while open");
        std::fs::write(&tmp, b"new\n").unwrap();
        std::fs::rename(&tmp, &p).expect("a rename over it while open");
        let held2 = open_shared(&p).unwrap();
        std::fs::rename(&p, &q).expect("a move while open");
        std::fs::remove_file(&q).expect("a delete while open");
        drop((held, held2));
    }

    #[test]
    fn a_target_is_a_first_line_of_80_characters_at_most() {
        assert_eq!(cap_line("cargo test\nsecret line"), "cargo test");
        let long = "x".repeat(TARGET_CAP);
        assert_eq!(cap_line(&long), long, "exactly 80: whole");
        let over = format!("{long}y");
        let c = cap_line(&over);
        assert_eq!(c.chars().count(), TARGET_CAP, "81: cut to 80 with its mark");
        assert!(c.ends_with('…'));
        assert_eq!(cap_line("  \n"), "");
    }

    #[test]
    fn the_worktree_fixture_gives_its_calls_results_notification_and_compaction_in_order() {
        let ev = events(&fixture("worktree-subagent-compact-relocated.jsonl"), G);
        let kinds: Vec<String> = ev
            .iter()
            .map(|e| match e {
                Event::ToolUse { name, .. } => format!("use {name}"),
                Event::ToolResult { async_agent: Some(a), .. } => format!("launched {a}"),
                Event::ToolResult { .. } => "result".into(),
                Event::TaskNotification { task_id, .. } => format!("note {task_id}"),
                Event::Compacted { .. } => "compacted".into(),
            })
            .collect();
        assert_eq!(kinds, ["use Write", "use Agent", "result", "launched a8f8f27e2f359095d", "note a8f8f27e2f359095d", "compacted"]);
        let Event::ToolUse { target, agent, at, .. } = &ev[1] else { unreachable!() };
        assert_eq!(target.as_deref(), Some("Answer 2+2 in one word"));
        assert_eq!(agent.as_ref().and_then(|a| a.subagent_type.as_deref()), Some("general-purpose"));
        assert_eq!(*at, clock::parse("2026-11-25T04:05:41.470Z"));
        let Event::TaskNotification { tool_use_id, .. } = &ev[4] else { unreachable!() };
        assert_eq!(tool_use_id.as_deref(), None, "the fixture's notification is cut before its tool-use-id closes");
    }

    #[test]
    fn another_conversations_records_are_never_events() {
        assert!(events(&fixture("worktree-subagent-compact-relocated.jsonl"), "475f712f-ca6b-429a-b5e9-acf779222fa9").is_empty());
        assert!(events(&fixture("plugin-sdk-noise.jsonl"), G).is_empty());
    }

    #[test]
    fn a_sidechain_call_and_an_interrupted_result() {
        let ev = events(&fixture("subagent-sidechain.jsonl"), G);
        assert!(matches!(&ev[0], Event::ToolUse { name, sidechain: true, .. } if name == "SubagentHandback"));
        assert!(matches!(&ev[1], Event::ToolResult { sidechain: true, is_error: false, .. }));
        let ev = events(&fixture("resumed-after-kill.jsonl"), "475f712f-ca6b-429a-b5e9-acf779222fa9");
        assert!(matches!(&ev[0], Event::ToolResult { interrupted: true, is_error: true, .. }), "{ev:?}");
    }
}
