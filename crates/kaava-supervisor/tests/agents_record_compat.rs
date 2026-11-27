//! P10's second half (the adapters plan, Task A2): Claude's record parser gives **byte-identical**
//! events over every transcript fixture before and after the tailer was split from it. The golden
//! file (`tests/fixtures/agent-records/claude.golden.txt`) was written by this test from the code
//! as it was before the split (`KAAVA_BLESS_RECORDS=1`), and is never written otherwise: every
//! event, file edit, prompt, usage record, check run, span and counter a [`Tail`] reads from each
//! fixture, whole and in two appends, and what the free functions (`events`, `file_edits`,
//! `prompts`, `runs`) give.
use std::{
    fmt::Write as _,
    io::Write as _,
    path::{Path, PathBuf},
};

use kaava_supervisor::agents::claude::tail::{self, Tail};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn golden_path() -> PathBuf {
    fixtures_dir().join("agent-records/claude.golden.txt")
}

/// Every `.jsonl` under `dir`, sorted by its path relative to the fixtures folder.
fn transcripts(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            transcripts(&p, out);
        } else if p.extension().is_some_and(|x| x == "jsonl") {
            out.push(p);
        }
    }
}

/// The first `sessionId` a fixture's records name (its own conversation).
fn session_of(bytes: &[u8]) -> String {
    bytes
        .split(|&b| b == b'\n')
        .filter_map(|l| serde_json::from_slice::<serde_json::Value>(l).ok())
        .find_map(|v| v.get("sessionId").and_then(|s| s.as_str()).map(str::to_owned))
        .unwrap_or_default()
}

fn batch_text(out: &mut String, label: &str, b: &tail::Batch) {
    writeln!(out, "  [{label}] restarted={} usage_span={:?}", b.restarted, b.usage_span).unwrap();
    writeln!(out, "  events={:?}", b.events).unwrap();
    writeln!(out, "  edits={:?}", b.edits).unwrap();
    writeln!(out, "  prompts={:?}", b.prompts).unwrap();
    writeln!(out, "  usage={:?}", b.usage).unwrap();
    writeln!(out, "  checks={:?}", b.checks).unwrap();
}

/// What the parser gives for every fixture, as text.
fn dump() -> String {
    let root = fixtures_dir();
    let mut files = Vec::new();
    transcripts(&root, &mut files);
    files.sort();
    assert!(files.len() >= 15, "the walk found {} transcripts", files.len());
    let mut out = String::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let bytes = std::fs::read(f).unwrap();
        let session = session_of(&bytes);
        writeln!(out, "== {rel} ({session})").unwrap();
        // The free functions.
        writeln!(out, "  events()={:?}", tail::events(&bytes, &session)).unwrap();
        writeln!(out, "  file_edits()={:?}", tail::file_edits(&bytes, &session)).unwrap();
        writeln!(out, "  prompts()={:?}", tail::prompts(&bytes, &session)).unwrap();
        writeln!(out, "  runs()={:?}", tail::runs(&bytes, &session, None)).unwrap();
        // A tail reading the whole file at once.
        let mut t = Tail::new(f.clone(), &session);
        let b = t.read().unwrap();
        batch_text(&mut out, "whole", &b);
        writeln!(out, "  counters reads={} parsed={} bytes={} usage_parsed={}", t.reads, t.parsed, t.bytes, t.usage_parsed).unwrap();
        // A tail reading it in two appends, cut in the middle of a line.
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("t.jsonl");
        let cut = bytes.len() / 2;
        std::fs::write(&copy, &bytes[..cut]).unwrap();
        let mut t = Tail::new(copy.clone(), &session);
        let first = t.read().unwrap();
        std::fs::OpenOptions::new().append(true).open(&copy).unwrap().write_all(&bytes[cut..]).unwrap();
        let second = t.read().unwrap();
        batch_text(&mut out, "first half", &first);
        batch_text(&mut out, "second half", &second);
        writeln!(out, "  counters reads={} parsed={} bytes={} usage_parsed={}", t.reads, t.parsed, t.bytes, t.usage_parsed).unwrap();
    }
    out
}

#[test]
fn claudes_records_are_byte_identical_to_the_golden_file() {
    let got = dump();
    let path = golden_path();
    if std::env::var_os("KAAVA_BLESS_RECORDS").is_some_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, got.as_bytes()).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).expect("the golden file (written before the split)");
    // Compare line by line, so a failure names the first line that differs.
    for (n, (g, w)) in got.lines().zip(want.lines()).enumerate() {
        assert_eq!(g, w, "line {} differs", n + 1);
    }
    assert_eq!(got.lines().count(), want.lines().count(), "a different number of lines");
    assert!(want.contains("ToolUse") && want.contains("FileEdit") && want.contains("Prompt") && want.contains("Run {"), "the golden file holds nothing to compare");
}
