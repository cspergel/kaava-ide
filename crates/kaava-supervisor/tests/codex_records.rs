//! Codex's records (the adapters plan, Task C3) over the synthetic rollouts in
//! `tests/fixtures/codex/` (their fields' sources in its README; verify with H-P1), through the
//! neutral tailer with Codex's parser, as the Spy would read them: shell calls, `apply_patch`'s
//! files, prompts of either history mode, results, `compacted`; everything else dropped.
use std::path::PathBuf;

use kaava_supervisor::agents::{
    Adapter, clock,
    codex::adapter::CODEX,
    record::{Event, FileEdit, Prompt, prompt_hash},
    tail::Tail,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex").join(name)
}

fn at(s: &str) -> Option<u64> {
    clock::parse(s)
}

fn tool(id: &str, name: &str, target: Option<&str>, t: &str) -> Event {
    Event::ToolUse { id: id.into(), name: name.into(), target: target.map(Into::into), sidechain: false, at: at(t), agent: None, todos: None, background: None }
}

fn result(id: &str, t: &str) -> Event {
    Event::ToolResult { id: id.into(), is_error: false, interrupted: false, sidechain: false, at: at(t), async_agent: None, agent: None, background_task: None }
}

fn edit(id: &str, path: &str, cwd: &str, t: &str) -> FileEdit {
    FileEdit { id: Some(id.into()), path: path.into(), cwd: Some(cwd.into()), sidechain: false, at: at(t) }
}

fn tail(name: &str) -> Tail {
    Tail::with_parser(fixture(name), CODEX.records("019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d").unwrap())
}

#[test]
fn a_legacy_rollout_gives_its_shell_calls_patches_prompt_and_results() {
    let mut t = tail("legacy.rollout");
    let b = t.read().unwrap();
    assert_eq!(
        b.events,
        [
            tool("call_exec_1", "exec_command", Some("cargo clippy --workspace"), "2026-11-27T09:15:12.100Z"),
            result("call_exec_1", "2026-11-27T09:15:20.700Z"),
            tool("call_patch_1", "apply_patch", Some("src/lib.rs"), "2026-11-27T09:15:22.300Z"),
            result("call_patch_1", "2026-11-27T09:15:22.900Z"),
            Event::Compacted { at: at("2026-11-27T09:30:00.000Z") },
            tool("call_local_1", "local_shell", Some("git status"), "2026-11-27T09:31:01.000Z"),
            tool("call_patch_2", "apply_patch", Some("old.css"), "2026-11-27T09:31:02.000Z"),
            // An older shell tool's arguments are not in the source read: no target.
            tool("call_legacy_1", "shell", None, "2026-11-27T09:31:03.000Z"),
        ]
    );
    assert_eq!(
        b.edits,
        [
            edit("call_patch_1", "src/lib.rs", r"C:\Work\Shop", "2026-11-27T09:15:22.300Z"),
            edit("call_patch_1", "notes/lint.md", r"C:\Work\Shop", "2026-11-27T09:15:22.300Z"),
            // The second turn's `turn_context` moved the folder.
            edit("call_patch_2", "old.css", r"C:\Work\Shop\web", "2026-11-27T09:31:02.000Z"),
        ]
    );
    assert_eq!(b.prompts, [Prompt { hash: prompt_hash("Fix the lint in src/lib.rs"), at: at("2026-11-27T09:15:09.030Z"), queued: false, alt: None }], "the event's, not the response item's copy");
    assert!(b.usage.is_empty() && b.checks.is_empty(), "usage is the forecaster's own read");
    // 21 lines; parsed: the meta, 2 contexts, the prompt, 10 response items, compacted (the
    // `task_*`, `token_count`, `agent_message`, `turn_aborted` events and `world_state` are not).
    assert_eq!(t.parsed, 15, "lines parsed");
}

#[test]
fn a_paginated_rollouts_prompt_is_its_user_messages_text() {
    let mut t = tail("paginated.rollout");
    let b = t.read().unwrap();
    assert_eq!(b.prompts, [Prompt { hash: prompt_hash("Run the tests\nand fix what fails"), at: at("2026-11-27T10:02:51.020Z"), queued: false, alt: None }]);
    assert_eq!(b.events, [tool("call_exec_a", "exec_command", Some("cargo test"), "2026-11-27T10:02:53.000Z"), result("call_exec_a", "2026-11-27T10:03:30.000Z")], "an output of content items is a result too");
    assert!(b.edits.is_empty());
}

#[test]
fn appended_lines_are_read_on_and_a_torn_one_once_whole() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("r.jsonl");
    let lines: Vec<&str> = include_str!("fixtures/codex/legacy.rollout").lines().collect();
    std::fs::write(&p, format!("{}\n{}", lines[..7].join("\n"), &lines[7][..30])).unwrap();
    let mut t = Tail::with_parser(p.clone(), CODEX.records("x").unwrap());
    let first = t.read().unwrap();
    assert_eq!(first.events, [tool("call_exec_1", "exec_command", Some("cargo clippy --workspace"), "2026-11-27T09:15:12.100Z")]);
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(format!("{}\n", &lines[7][30..]).as_bytes()).unwrap();
    assert_eq!(t.read().unwrap().events, [result("call_exec_1", "2026-11-27T09:15:20.700Z")]);
}
