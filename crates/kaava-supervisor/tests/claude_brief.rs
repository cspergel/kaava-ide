//! The recovery brief's transcript part over the fixtures (Phase 1 plan, Task 12; C§7), and E9:
//! nothing of a transcript beyond the brief's capped items is ever kept.
use std::path::PathBuf;

use kaava_supervisor::agents::claude::{
    brief::{self, CALL_CAP, FILES_CAP, TEXT_CAP},
    transcript::{self, MAX_BACK, Window},
};
use serde_json::Value;

const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";
const P: &str = "917e8226-72f4-4aad-be86-7c89bcfddeec";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)
}

fn of(name: &str, id: &str) -> kaava_ipc::Brief {
    brief::build(&transcript::tail(&fixture(name), MAX_BACK).unwrap(), id)
}

#[test]
fn the_call_in_flight_when_the_tab_was_closed() {
    let b = of("clear-then-killed-mid-tool.jsonl", A);
    assert_eq!(b.in_flight.as_deref(), Some("PowerShell: ping -n 30 127.0.0.1 (interrupted: outcome unknown)"));
    assert!(b.last_prompt.as_deref().is_some_and(|p| p.starts_with("Run the shell command `ping -n 30 127.0.0.1`")), "{:?}", b.last_prompt);
    assert_eq!(b.unreadable, 0);
}

/// The fixture's torn line is the `tool_use` record itself (cut in half, no final newline): it is
/// skipped, not parsed and not counted, so the call it held is not known, and nothing is guessed;
/// the records before it still give the last prompt.
#[test]
fn a_torn_last_line_is_skipped_not_guessed_at() {
    let b = of("truncated-mid-line.jsonl", A);
    assert_eq!(b.unreadable, 0, "the torn line was parsed (and failed)");
    assert_eq!(b.in_flight, None, "a call guessed from a torn line");
    assert!(b.last_prompt.as_deref().is_some_and(|p| p.starts_with("Run the shell command `ping -n 30 127.0.0.1`")), "{:?}", b.last_prompt);
    // The same file with its last line whole again: the call is found.
    let whole = std::fs::read(fixture("clear-then-killed-mid-tool.jsonl")).unwrap();
    let torn = std::fs::read(fixture("truncated-mid-line.jsonl")).unwrap();
    assert!(whole.starts_with(&torn[..torn.len() - 10]), "the fixtures drifted apart");
}

#[test]
fn after_a_resume_the_interrupted_call_is_marked_by_its_denial_kind() {
    let b = of("resumed-after-kill.jsonl", A);
    assert_eq!(b.in_flight.as_deref(), Some("a tool call (interrupted: outcome unknown)"));
    assert_eq!(b.last_prompt.as_deref(), Some("What is 7+7? Answer in one word."));
    assert_eq!(b.last_reply.as_deref(), Some("Fourteen."));
}

#[test]
fn a_worktree_session_files_subagent_compaction_and_base() {
    let b = of("worktree-subagent-compact-relocated.jsonl", G);
    assert!(b.files.iter().any(|f| f.ends_with("notes.txt")), "{:?}", b.files);
    assert_eq!(b.lost, Vec::<String>::new(), "the subagent finished (its task-notification came)");
    assert_eq!(b.compacted.as_deref(), Some("compacted at 2026-11-25T04:07:21.085Z (manual)"));
    assert_eq!(b.git_base.as_deref(), Some("9e6ccc40afb8c4db6689d563e9679e47f21c10cf"));
    assert_eq!(b.in_flight, None, "every call was answered");
}

#[test]
fn a_subagent_with_no_notification_is_lost() {
    // The same session with its task-notification removed: the subagent never reported back.
    let text = std::fs::read_to_string(fixture("worktree-subagent-compact-relocated.jsonl")).unwrap();
    let cut: String = text.split_inclusive('\n').filter(|l| !l.contains("<task-notification>")).collect();
    let b = brief::build(&Window { len: cut.len() as u64, bytes: cut.into_bytes(), cut: false }, G);
    assert_eq!(b.lost, ["Answer 2+2 in one word (was still running, lost)"]);
}

#[test]
fn an_answered_permission_prompt_is_not_in_flight() {
    let b = of("permission-denied.jsonl", P);
    assert_eq!(b.in_flight, None);
    assert_eq!(b.last_prompt.as_deref(), Some("Create a file perm.txt containing the word hi."));
    assert!(b.files.iter().any(|f| f.ends_with("perm.txt")), "a Write call's file counts, answered or not: {:?}", b.files);
}

/// L18: another program's transcript, read as this conversation's, gives nothing of it.
#[test]
fn another_programs_transcript_is_never_read() {
    let b = of("plugin-sdk-noise.jsonl", A);
    assert_eq!((b.last_prompt, b.last_reply, b.in_flight, b.files.len()), (None, None, None, 0));
}

fn brief_of(records: &[String]) -> kaava_ipc::Brief {
    let s: String = records.iter().map(|r| format!("{r}\n")).collect();
    brief::build(&Window { len: s.len() as u64, bytes: s.into_bytes(), cut: false }, A)
}

fn user(content: &str, extra: &str) -> String {
    format!(r#"{{"type":"user","sessionId":"{A}"{extra},"message":{{"role":"user","content":{}}}}}"#, serde_json::to_string(content).unwrap())
}

/// The caps at their edge: exactly 500 characters kept whole; 501 cut to 500 and marked.
#[test]
fn a_prompt_and_a_reply_are_capped_at_500_characters() {
    let at = "é".repeat(TEXT_CAP);
    assert_eq!(brief_of(&[user(&at, "")]).last_prompt.as_deref(), Some(at.as_str()));
    let over = format!("{at}x");
    let b = brief_of(&[user(&over, ""), format!(r#"{{"type":"assistant","sessionId":"{A}","message":{{"content":[{{"type":"text","text":{}}}]}}}}"#, serde_json::to_string(&over).unwrap())]);
    assert_eq!(b.last_prompt, Some(format!("{at}…")));
    assert_eq!(b.last_reply, Some(format!("{at}…")));
}

/// What is not a prompt: a tool's result (even with text in it), a task notification, a system
/// reminder; the real prompt before them is the last one.
#[test]
fn tool_results_and_notifications_are_not_prompts() {
    let b = brief_of(&[
        user("the real prompt", ""),
        user("tool output text that must not be kept", r#","toolUseResult":{"stdout":"x"}"#),
        user("<task-notification>\n<task-id>a1</task-id>", ""),
        user("<system-reminder>be brief</system-reminder>", ""),
    ]);
    assert_eq!(b.last_prompt.as_deref(), Some("the real prompt"));
}

/// A torn last line that holds what the forward pass looks for is still never parsed (nor
/// counted as unreadable).
#[test]
fn a_torn_tool_call_is_neither_parsed_nor_counted() {
    let mut s = user("ask", "");
    s.push('\n');
    s.push_str(&format!(r#"{{"type":"assistant","sessionId":"{A}","message":{{"content":[{{"type":"tool_use","id":"t9","name":"Bash","input":{{"command":"sle"#));
    let b = brief::build(&Window { len: s.len() as u64, bytes: s.into_bytes(), cut: false }, A);
    assert_eq!((b.unreadable, b.in_flight), (0, None));
}

/// A string holding U+2028 (or `\r`) doesn't split a record.
#[test]
fn a_line_separator_in_a_string_does_not_split_a_record() {
    let rec = format!(r#"{{"type":"user","sessionId":"{A}","message":{{"role":"user","content":"one two{}three\r"}}}}"#, '\u{2028}');
    let s = format!("{rec}\n");
    let b = brief::build(&Window { len: s.len() as u64, bytes: s.into_bytes(), cut: false }, A);
    assert_eq!(b.last_prompt.as_deref(), Some("one\u{2028}two\u{2028}three\r"));
    assert_eq!(b.unreadable, 0);
}

/// E9: every item within its cap, and none of a transcript's other text (tool results, thinking,
/// replies past the cap) in what is kept.
#[test]
fn e9_nothing_beyond_the_capped_items_is_kept() {
    for (name, id) in [
        ("clear-then-killed-mid-tool.jsonl", A),
        ("truncated-mid-line.jsonl", A),
        ("resumed-after-kill.jsonl", A),
        ("worktree-subagent-compact-relocated.jsonl", G),
        ("permission-denied.jsonl", P),
        ("forked.jsonl", "2488c0af-87b6-4c99-9c91-69d76b18fc88"),
    ] {
        let b = of(name, id);
        let kept = serde_json::to_string(&b).unwrap();
        for t in [&b.last_prompt, &b.last_reply] {
            assert!(t.as_ref().is_none_or(|t| t.chars().count() <= TEXT_CAP + 1), "{name}: {t:?}");
        }
        assert!(b.in_flight.as_ref().is_none_or(|t| t.chars().count() <= CALL_CAP + 1 + " (interrupted: outcome unknown)".len()), "{name}");
        assert!(b.files.len() <= FILES_CAP);
        for other in other_text(name) {
            assert!(!kept.contains(&other), "{name}: kept {other:?}");
        }
    }
}

/// A transcript's text that is not a brief item: tool results, thinking, and what tool results
/// carry, 16 characters or more.
fn other_text(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in std::fs::read_to_string(fixture(name)).unwrap().lines() {
        let Ok(r) = serde_json::from_str::<Value>(line) else { continue };
        if let Some(Value::Array(blocks)) = r.get("message").and_then(|m| m.get("content")) {
            for b in blocks {
                match b.get("type").and_then(Value::as_str) {
                    Some("tool_result") => collect(b.get("content"), &mut out),
                    Some("thinking") => collect(b.get("thinking"), &mut out),
                    _ => {}
                }
            }
        }
        collect(r.get("toolUseResult"), &mut out);
    }
    out.retain(|s| s.chars().count() >= 16);
    out
}

fn collect(v: Option<&Value>, out: &mut Vec<String>) {
    match v {
        Some(Value::String(s)) => out.push(s.clone()),
        Some(Value::Array(a)) => a.iter().for_each(|x| collect(Some(x), out)),
        Some(Value::Object(o)) => o.iter().filter(|(k, _)| !matches!(k.as_str(), "filePath" | "file_path" | "agentId" | "status" | "type")).for_each(|(_, x)| collect(Some(x), out)),
        _ => {}
    }
}

/// A 64 MiB transcript: its brief in 200 ms (release).
#[test]
#[ignore = "perf: run in release with --ignored"]
fn a_64_mib_transcript_is_briefed_within_200_ms() {
    let filler = format!(r#"{{"type":"progress","sessionId":"{A}","data":"{}"}}"#, "x".repeat(1000));
    let mut s = String::with_capacity(65 << 20);
    while s.len() < 64 << 20 {
        s.push_str(&filler);
        s.push('\n');
    }
    s.push_str(&format!(r#"{{"type":"user","sessionId":"{A}","message":{{"role":"user","content":"the last prompt"}}}}"#));
    s.push('\n');
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.jsonl");
    std::fs::write(&p, &s).unwrap();
    let t = std::time::Instant::now();
    let b = brief::build(&transcript::tail(&p, MAX_BACK).unwrap(), A);
    let took = t.elapsed();
    assert_eq!(b.last_prompt.as_deref(), Some("the last prompt"));
    assert!(took.as_millis() <= 200, "{took:?}");
}
