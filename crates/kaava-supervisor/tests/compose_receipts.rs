//! The composer's receipts from the transcript (the controller plan, M1.2; C4), over Claude's own
//! records: the recorded fixtures' prompts, and the Spy's reader handing the lead's prompts (never
//! a subagent's) to the receipts.
use std::{io::Write, path::PathBuf};

use kaava_supervisor::agents::claude::{
    folder,
    spy_watch::Reader,
    tail::{self, prompt_hash},
};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
}

/// A plain `user` prompt (the resumed session's), by its whole text; and the worktree session's two
/// `queue-operation` enqueues (queued), while its dequeues, meta records and the compact summary
/// are no prompts.
#[test]
fn the_fixtures_prompts_are_found() {
    let resumed = tail::prompts(&fixture("resumed-after-kill.jsonl"), "475f712f-ca6b-429a-b5e9-acf779222fa9");
    let texts = ["Did that ping finish? Answer in one sentence, and do not run anything.", "What is 7+7? Answer in one word."];
    // Between them, the `-p --resume`'s prompt went through the queue (its text dropped from the
    // fixture): one enqueue, its dequeue no prompt.
    assert_eq!(resumed.iter().map(|p| (p.hash, p.queued)).collect::<Vec<_>>(), [(prompt_hash(texts[0]), false), (prompt_hash("[queued prompt dropped]"), true), (prompt_hash(texts[1]), false)]);
    let wt = tail::prompts(&fixture("worktree-subagent-compact-relocated.jsonl"), "12defb8e-6b59-489a-a48b-d928938494d6");
    let queued: Vec<_> = wt.iter().filter(|p| p.queued).collect();
    assert_eq!(queued.len(), 2, "{wt:?}");
    assert!(queued.iter().all(|p| p.hash == prompt_hash("[queued prompt dropped]")));
    assert!(!wt.iter().any(|p| p.hash == prompt_hash("caveat")));
    // The compact summary and the meta records: none of the prompts.
    assert_eq!(wt.len(), 2 + 4, "{wt:?}");
}

const G: &str = "8d0b7e52-1c94-4a3f-b6e2-5f9a0c3d1e74";

fn user(text: &str, sidechain: bool) -> String {
    format!("{{\"type\":\"user\",\"isSidechain\":{sidechain},\"sessionId\":\"{G}\",\"timestamp\":\"2026-11-26T14:00:00.000Z\",\"message\":{{\"role\":\"user\",\"content\":{}}}}}\n", serde_json::to_string(text).unwrap())
}

fn append(path: &std::path::Path, text: &str) {
    std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

/// The Spy's reader: the lead's prompt once, each read only what is new; a subagent's own
/// transcript (its lead's words to it) gives none.
#[test]
fn the_reader_hands_on_the_leads_prompts_only() {
    let dir = tempfile::tempdir().unwrap();
    let claude = dir.path().join("claude");
    let cwd = dir.path().join("work").to_string_lossy().into_owned();
    let project = claude.join("projects").join(folder::encode(&cwd));
    std::fs::create_dir_all(project.join(G).join("subagents")).unwrap();
    let lead = project.join(format!("{G}.jsonl"));
    append(&lead, &user("fix it\nplease", false));
    let mut r = Reader::new(&claude, G, Some(cwd.clone()), None);
    r.refresh();
    let got = r.take_prompts();
    assert_eq!(got.iter().map(|p| p.hash).collect::<Vec<_>>(), [prompt_hash("fix it\rplease")]);
    append(&project.join(G).join("subagents").join("agent-c1.jsonl"), &user("the child's task", false));
    r.refresh();
    assert!(r.take_prompts().is_empty(), "a subagent's prompt, or the lead's read twice");
    append(&lead, &user("again", false));
    r.refresh();
    assert_eq!(r.take_prompts().iter().map(|p| p.hash).collect::<Vec<_>>(), [prompt_hash("again")]);
}
