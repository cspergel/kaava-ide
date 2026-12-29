//! The permission mode, shown (the controller plan, M2.9; MC20): read from the lead's transcript
//! (`permission-mode` records and each user record's `permissionMode`), carried by the Spy's lead,
//! never guessed (a name Kaava doesn't know is `other`), and never switched: no Shift+Tab is ever
//! typed (a source test).
use std::path::PathBuf;

use kaava_ipc::PermissionMode;
use kaava_supervisor::agents::{
    claude::{records, spy::Spy},
    tail::Tail,
};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
}

const S: &str = "917e8226-72f4-4aad-be86-7c89bcfddeec";

fn mode_line(m: &str) -> String {
    format!("{{\"type\": \"permission-mode\", \"permissionMode\": \"{m}\", \"sessionId\": \"{S}\"}}\n")
}

fn user_line(m: &str, sidechain: bool, session: &str) -> String {
    format!("{{\"type\": \"user\", \"isSidechain\": {sidechain}, \"permissionMode\": \"{m}\", \"sessionId\": \"{session}\", \"message\": {{\"role\": \"user\", \"content\": \"hi\"}}}}\n")
}

/// The recorded sessions (Claude Code 2.1.330): the last mode each names.
#[test]
fn the_recorded_sessions_name_their_mode() {
    assert_eq!(records::permission_mode(&fixture("permission-denied.jsonl"), S).as_deref(), Some("default"));
    assert_eq!(records::permission_mode(&fixture("forked.jsonl"), "2488c0af-87b6-4c99-9c91-69d76b18fc88").as_deref(), Some("auto"));
    // A resumed session: auto at first, then a user record in default mode, the last word.
    assert_eq!(records::permission_mode(&fixture("resumed-after-kill.jsonl"), "475f712f-ca6b-429a-b5e9-acf779222fa9").as_deref(), Some("default"));
    // Another session's records name nothing for this one.
    assert_eq!(records::permission_mode(&fixture("permission-denied.jsonl"), "another"), None);
}

/// Each known mode through the tailer and the Spy, as Claude names it; an unknown one is `other`;
/// a subagent's (sidechain) and another conversation's records are not the lead's; a read that
/// names none keeps the last; the boundary: the first record naming one sets it.
#[test]
fn each_mode_is_read_and_an_unknown_one_is_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    std::fs::write(&path, "").unwrap();
    let mut tail = Tail::new(path.clone(), S);
    let mut spy = Spy::new(None);
    let mut step = |bytes: &str| {
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut f, bytes.as_bytes()).unwrap();
        let batch = tail.read().unwrap();
        spy.lead_mode(batch.permission_mode.as_deref());
        spy.state().lead.permission_mode
    };
    assert_eq!(step("{\"type\": \"system\", \"sessionId\": \"x\"}\n"), None, "no mode before one is named");
    for (word, want) in [("default", PermissionMode::Default), ("acceptEdits", PermissionMode::AcceptEdits), ("plan", PermissionMode::Plan), ("auto", PermissionMode::Auto), ("bypassPermissions", PermissionMode::BypassPermissions), ("dontAsk", PermissionMode::DontAsk), ("somethingNew", PermissionMode::Other)] {
        assert_eq!(step(&mode_line(word)), Some(want), "{word}");
    }
    assert_eq!(step(&user_line("plan", false, S)), Some(PermissionMode::Plan), "a user record's own mode");
    assert_eq!(step(&user_line("auto", true, S)), Some(PermissionMode::Plan), "a sidechain's mode taken");
    assert_eq!(step(&user_line("auto", false, "another")), Some(PermissionMode::Plan), "another conversation's mode taken");
    assert_eq!(step("{\"type\": \"assistant\", \"sessionId\": \"x\", \"message\": {\"content\": [{\"type\": \"tool_use\", \"id\": \"a\", \"name\": \"Read\", \"input\": {}}]}}\n"), Some(PermissionMode::Plan), "a read naming none forgot it");
    // Two in one read: the last.
    assert_eq!(step(&(mode_line("default") + &mode_line("acceptEdits"))), Some(PermissionMode::AcceptEdits));
}

/// The model and effort of the lead's newest turn, through the same tail and Spy: a change shows, and a
/// made-up name, a subagent's, another conversation's, an error's or a turn that names none change nothing.
#[test]
fn the_leads_model_and_effort_are_its_newest_turns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    std::fs::write(&path, "").unwrap();
    let mut tail = Tail::new(path.clone(), S);
    let mut spy = Spy::new(None);
    let turn = |session: &str, model: &str, more: &str, content: &str| format!("{{\"type\":\"assistant\",\"sessionId\":\"{session}\",\"timestamp\":\"2026-12-20T10:00:00.000Z\"{more},\"message\":{{\"id\":\"m\",\"model\":\"{model}\",\"content\":[{content}],\"usage\":{{\"output_tokens\":1}}}}}}\n");
    let (said, call) = (r#"{"type":"text","text":"hi"}"#, r#"{"type":"tool_use","id":"a","name":"Read","input":{}}"#);
    let mut step = |bytes: String| {
        std::io::Write::write_all(&mut std::fs::OpenOptions::new().append(true).open(&path).unwrap(), bytes.as_bytes()).unwrap();
        let batch = tail.read().unwrap();
        if batch.restarted {
            spy.lead_restarted();
        }
        spy.lead_model(batch.model);
        let lead = spy.state().lead;
        (lead.model, lead.effort)
    };
    let is = |m: &str, e: Option<&str>| (Some(m.to_owned()), e.map(str::to_owned));
    assert_eq!(step(mode_line("plan")), (None, None), "none before a turn");
    assert_eq!(step(turn(S, "<synthetic>", "", said)), (None, None), "a made-up name");
    assert_eq!(step(turn(S, "model-a", r#","effort":"high""#, said)), is("model-a", Some("high")));
    assert_eq!(step(turn(S, "model-b", r#","effort":"low""#, call)), is("model-b", Some("low")), "a turn with a call");
    for (why, line) in [("made up", turn(S, "<synthetic>", r#","effort":"max""#, said)), ("a subagent's", turn(S, "model-x", r#","isSidechain":true,"effort":"max""#, call)), ("another conversation's", turn("another", "model-x", r#","effort":"max""#, said)), ("an error's", turn(S, "model-x", r#","isApiErrorMessage":true"#, said)), ("the user's words", user_line("plan", false, S)), ("half a line", turn(S, "model-x", "", said).trim_end().to_owned())] {
        assert_eq!(step(line), is("model-b", Some("low")), "{why}");
    }
    // Its end: that turn counts now, and gives no effort; then two in one read, the last.
    assert_eq!(step("\n".into()), is("model-x", None));
    assert_eq!(step(turn(S, "model-a", "", said) + &turn(S, "model-c", r#","effort":7"#, call)), is("model-c", None));
    assert_eq!(records::permission_mode(&std::fs::read(&path).unwrap(), S).as_deref(), Some("plan"));
}

/// Never switched (MC20): no Shift+Tab, in any encoding a terminal sends (VT `ESC [ Z`, kitty's
/// `CSI 9;2u`, win32-input-mode's Tab with Shift), is written anywhere in the send primitive, the
/// session, the records or the Spy.
#[test]
fn no_shift_tab_is_ever_typed() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    for f in ["compose.rs", "session.rs", "agents/claude/records.rs", "agents/claude/spy.rs", "agents/claude/spy_watch.rs", "plan_watch.rs"] {
        let text = std::fs::read_to_string(src.join(f)).unwrap();
        for needle in ["[Z", "\\x1b[Z", "\\u{1b}[Z", "9;2u", "9;15;9;1;16", "BackTab", "shift_tab"] {
            assert!(!text.contains(needle), "{f} holds {needle:?}");
        }
    }
}
