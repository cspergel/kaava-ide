//! The Spy's transcript tailer (the Spy plan, Task 2): offsets, `\n` only, a torn line held, the
//! last 8 MiB of a big file at first, a moved file followed, and no handle kept between reads
//! (gate A5's tailer half).
use std::{
    io::Write,
    path::{Path, PathBuf},
};

use kaava_supervisor::agents::claude::tail::{self, Event, FIRST_READ_MAX, Tail};

const G: &str = "12defb8e-6b59-489a-a48b-d928938494d6";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
}

fn append(path: &Path, bytes: &[u8]) {
    std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(bytes).unwrap();
}

fn call(id: &str, command: &str) -> String {
    format!(
        "{{\"type\":\"assistant\",\"sessionId\":\"{G}\",\"isSidechain\":false,\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"Bash\",\"input\":{{\"command\":{}}}}}]}}}}\n",
        serde_json::to_string(command).unwrap()
    )
}

fn targets(ev: &[Event]) -> Vec<String> {
    ev.iter().filter_map(|e| if let Event::ToolUse { target, .. } = e { target.clone() } else { None }).collect()
}

/// A fixture appended in pieces, cut anywhere (inside a record, inside a multi-byte character),
/// gives the events the whole file gives, each once, in order.
#[test]
fn a_fixture_read_in_pieces_gives_the_whole_files_events() {
    for (name, id) in [("worktree-subagent-compact-relocated.jsonl", G), ("permission-denied.jsonl", "917e8226-72f4-4aad-be86-7c89bcfddeec"), ("resumed-after-kill.jsonl", "475f712f-ca6b-429a-b5e9-acf779222fa9")] {
        let whole = fixture(name);
        let want = tail::events(&whole, id);
        assert!(!want.is_empty(), "{name}");
        // Byte by byte for the small one (every cut), coarser for the others (each open costs).
        let steps: &[usize] = if whole.len() < 4096 { &[1, 7, 333] } else { &[13, 333, 4096] };
        for &step in steps {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join("t.jsonl");
            std::fs::write(&p, b"").unwrap();
            let mut t = Tail::new(p.clone(), id);
            let mut got = Vec::new();
            for piece in whole.chunks(step) {
                append(&p, piece);
                got.extend(t.read().unwrap().events);
            }
            assert_eq!(got, want, "{name} in {step}-byte pieces");
        }
    }
}

/// U+2028 and `\r` inside a string do not split a record (C§3): one call, its whole first line.
#[test]
fn a_line_separator_in_a_string_does_not_split_a_record() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.jsonl");
    append(&p, call("t1", "echo one\u{2028}two\u{2029}three\r").as_bytes());
    let mut t = Tail::new(p, G);
    let ev = t.read().unwrap().events;
    assert_eq!(targets(&ev), ["echo one\u{2028}two\u{2029}three"], "{ev:?}");
}

/// A last line without its `\n` (Claude mid-write) is held, never parsed, and read whole once the
/// append completes it.
#[test]
fn a_torn_last_line_is_held_until_its_newline() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.jsonl");
    let rec = call("t1", "cargo test");
    let (a, b) = rec.as_bytes().split_at(rec.len() / 2);
    append(&p, a);
    let mut t = Tail::new(p.clone(), G);
    assert!(t.read().unwrap().events.is_empty());
    assert_eq!(t.parsed, 0, "the torn half was parsed");
    // Whole but for its newline: still torn.
    append(&p, &b[..b.len() - 1]);
    assert!(t.read().unwrap().events.is_empty());
    assert_eq!(t.parsed, 0);
    append(&p, b"\n");
    assert_eq!(targets(&t.read().unwrap().events), ["cargo test"]);
    assert!(t.read().unwrap().events.is_empty(), "read twice");
}

/// The prefilter: a 300 KB `api-request-blob` line, and lines with nothing the Spy reads, are
/// never parsed.
#[test]
fn lines_without_a_needle_are_never_parsed() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.jsonl");
    append(&p, format!("{{\"type\":\"api-request-blob\",\"sessionId\":\"{G}\",\"blob\":\"{}\"}}\n", "x".repeat(300 * 1024)).as_bytes());
    append(&p, format!("{{\"type\":\"ai-title\",\"aiTitle\":\"t\",\"sessionId\":\"{G}\"}}\n").as_bytes());
    let mut t = Tail::new(p.clone(), G);
    assert!(t.read().unwrap().events.is_empty());
    assert_eq!(t.parsed, 0, "a line the Spy needs nothing from was parsed");
    append(&p, call("t2", "ls").as_bytes());
    t.read().unwrap();
    assert_eq!(t.parsed, 1);
}

/// A6: the first read of a 64 MiB transcript reads at most its last 8 MiB (from the first `\n` in
/// them), and the calls there are found; a call before that window is not.
#[test]
fn a6_a_big_files_first_read_takes_only_its_last_8_mib() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.jsonl");
    let filler = format!("{{\"type\":\"progress\",\"sessionId\":\"{G}\",\"data\":\"{}\"}}\n", "x".repeat(1000));
    let mut s = call("early", "the early call");
    while s.len() < 64 << 20 {
        s.push_str(&filler);
    }
    s.push_str(&call("late", "the late call"));
    std::fs::write(&p, &s).unwrap();
    let mut t = Tail::new(p.clone(), G);
    let ev = t.read().unwrap().events;
    assert!(t.bytes <= FIRST_READ_MAX, "read {} bytes", t.bytes);
    assert_eq!(targets(&ev), ["the late call"]);
    append(&p, call("next", "the next call").as_bytes());
    assert_eq!(targets(&t.read().unwrap().events), ["the next call"]);
    assert!(t.bytes <= FIRST_READ_MAX + 4096);
}

/// The same in release, timed: the first catch-up of a 64 MiB transcript within 200 ms.
#[test]
#[ignore = "perf: run in release with --ignored"]
fn a6_a_big_files_first_read_within_200_ms() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.jsonl");
    let line = call("c", "cargo test -p kaava-ipc");
    let mut s = String::with_capacity(65 << 20);
    while s.len() < 64 << 20 {
        s.push_str(&line);
    }
    std::fs::write(&p, &s).unwrap();
    let mut t = Tail::new(p, G);
    let at = std::time::Instant::now();
    let ev = t.read().unwrap().events;
    let took = at.elapsed();
    assert!(!ev.is_empty());
    assert!(took.as_millis() <= 200, "{took:?}");
}

/// A worktree's exit moves the transcript (same file, C§4): followed from where it was, nothing
/// read twice. Another file under the name, or one that shrank, is read again from its start.
#[test]
fn a_moved_file_is_followed_and_a_replaced_one_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let p = a.join("t.jsonl");
    append(&p, call("t1", "one").as_bytes());
    let mut t = Tail::new(p.clone(), G);
    assert_eq!(targets(&t.read().unwrap().events), ["one"]);
    let q = b.join("t.jsonl");
    std::fs::rename(&p, &q).unwrap();
    append(&q, call("t2", "two").as_bytes());
    t.moved_to(q.clone());
    let batch = t.read().unwrap();
    assert!(!batch.restarted);
    assert_eq!(targets(&batch.events), ["two"]);

    // Replaced: another file, the same name.
    std::fs::remove_file(&q).unwrap();
    append(&q, call("t3", "three").as_bytes());
    append(&q, call("t4", "four").as_bytes());
    let batch = t.read().unwrap();
    assert!(batch.restarted);
    assert_eq!(targets(&batch.events), ["three", "four"]);
    // Shrunk (cut back): from its start too.
    std::fs::write(&q, call("t5", "five")).unwrap();
    let batch = t.read().unwrap();
    assert!(batch.restarted);
    assert_eq!(targets(&batch.events), ["five"]);
}

/// A5 (the tailer's half): no handle is kept between reads, so the folder holding the file can be
/// renamed after a read; and while a tailer reads in a loop, renames over the file, moves of it and
/// its deletion never fail on the writer's side.
#[test]
fn a5_no_handle_is_kept_and_claudes_renames_never_fail() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("session");
    std::fs::create_dir_all(&folder).unwrap();
    let p = folder.join("t.jsonl");
    append(&p, call("t1", "one").as_bytes());
    let mut t = Tail::new(p.clone(), G);
    t.read().unwrap();
    let moved = dir.path().join("session-moved");
    std::fs::rename(&folder, &moved).expect("a handle on the file was kept: its folder can't be moved");
    std::fs::rename(&moved, &folder).unwrap();

    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader = {
        let (stop, p) = (stop.clone(), p.clone());
        std::thread::spawn(move || {
            let mut t = Tail::new(p, G);
            let mut reads = 0u64;
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                if t.read().is_ok() {
                    reads += 1;
                }
            }
            reads
        })
    };
    let tmp = folder.join("t.jsonl.tmp");
    for i in 0..300 {
        std::fs::write(&tmp, call(&format!("r{i}"), "x")).unwrap();
        std::fs::rename(&tmp, &p).unwrap_or_else(|e| panic!("a rename over the file failed while read: {e}"));
        let away = folder.join("away.jsonl");
        std::fs::rename(&p, &away).unwrap_or_else(|e| panic!("a move of the file failed while read: {e}"));
        std::fs::remove_file(&away).unwrap_or_else(|e| panic!("a delete failed while read: {e}"));
        std::fs::write(&p, b"").unwrap();
    }
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(reader.join().unwrap() > 0, "the reader never read");
}
