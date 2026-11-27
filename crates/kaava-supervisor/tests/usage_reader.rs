//! The usage reader (the quota forecaster plan, Task 2; gate U4): every message counted once,
//! nothing lost, over Task 1's fixtures and a synthetic set of 10 000 messages split over 1 to 4
//! records; torn lines, moves, restarts and a crash between the writes; the Spy's tail as the live
//! path. Scratch folders only, synthetic transcripts with made-up values.

use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    time::SystemTime,
};

use kaava_supervisor::{
    agents::claude::tail::{FIRST_READ_MAX, Tail},
    state::{Db, system_clock},
    usage::{
        attrib::Links,
        buckets,
        model::Attribution,
        prices::Tokens,
        reader::{Counted, Reader, SpyUsage, scan_list},
        record::Entry,
    },
};

const MAIN: &str = "3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
}

/// `[input, output, cache writes, cache reads]` of `events` for `conversation` (all with `None`).
fn totals(events: &[Counted], conversation: Option<&str>) -> [u64; 4] {
    events.iter().filter(|e| conversation.is_none_or(|c| e.conversation == c)).fold([0; 4], |a, e| [a[0] + e.tokens.input, a[1] + e.tokens.output, a[2] + e.tokens.cache_write(), a[3] + e.tokens.cache_read])
}

fn reader() -> Reader {
    Reader::new()
}

/// A scratch Claude `projects/` folder with Task 1's usage fixtures where Claude Code puts them.
fn projects_with_fixtures(root: &Path) -> PathBuf {
    let projects = root.join("projects");
    let folder = projects.join("C--Users-USER-scratch-u");
    std::fs::create_dir_all(folder.join(MAIN).join("subagents")).unwrap();
    std::fs::write(folder.join(format!("{MAIN}.jsonl")), fixture("usage-split-records.jsonl")).unwrap();
    std::fs::write(folder.join(MAIN).join("subagents").join("agent-a3f09c2d7b81e4650.jsonl"), fixture("usage-subagent.jsonl")).unwrap();
    std::fs::write(folder.join("0b6f1c8e-sdk.jsonl"), fixture("sdk-background-usage.jsonl")).unwrap();
    std::fs::write(folder.join("agent-a77e0c13b9d2f4a1.jsonl"), fixture("sdk-background-usage-2.0.77.jsonl")).unwrap();
    std::fs::write(folder.join("8d0b7e52-1c94-4a3f-b6e2-5f9a0c3d1e74.jsonl"), fixture("limit-hit.jsonl")).unwrap();
    // Not transcripts: never read.
    std::fs::create_dir_all(folder.join(MAIN).join("tool-results")).unwrap();
    std::fs::write(folder.join(MAIN).join("tool-results").join("t.jsonl"), b"{\"usage\":1}\n").unwrap();
    std::fs::write(folder.join(MAIN).join("subagents").join("agent-a3f09c2d7b81e4650.meta.json"), b"{}").unwrap();
    projects
}

#[test]
fn the_fixtures_count_each_message_once_with_subagents_under_their_parent_and_sdk_sessions_apart() {
    let dir = tempfile::tempdir().unwrap();
    let projects = projects_with_fixtures(dir.path());
    let list = scan_list(&projects, SystemTime::now());
    assert_eq!(list.len(), 5, "the five transcripts, nothing else: {list:?}");
    let mut r = reader();
    for p in &list {
        r.read_file(p).unwrap();
    }
    let events = r.events().to_vec();
    // The README's totals: the main file's and its subagent's, under the parent's conversation.
    assert_eq!(totals(&events, Some(MAIN)), [12 + 8, 1_775 + 860, 13_200 + 9_500, 78_900 + 8_000]);
    assert_eq!(totals(&events, Some("8d0b7e52-1c94-4a3f-b6e2-5f9a0c3d1e74")), [10, 300, 2_000, 40_000], "the hit's zero usage adds nothing");
    let sdk: Vec<&Counted> = events.iter().filter(|e| e.entry == Entry::Sdk).collect();
    assert_eq!(sdk.iter().map(|e| e.tokens.total()).sum::<u64>(), (5 + 240 + 5_600 + 5_200) + (2_100 + 105));
    // Attribution: the plugin's SDK sessions are background; the CLI ones another terminal until a
    // tab links them, then the tab's (their earlier records included).
    let mut links = Links::default();
    assert!(sdk.iter().all(|e| links.of(&e.conversation, e.entry).0 == Attribution::Background));
    assert_eq!(links.of(MAIN, Entry::Cli).0, Attribution::OtherTerminal);
    links.open.insert(MAIN.into(), 4);
    assert_eq!(links.of(MAIN, Entry::Cli), (Attribution::KaavaTab, "4".into()));
    assert!(sdk.iter().all(|e| links.of(&e.conversation, e.entry).0 == Attribution::Background), "a background session is never a Kaava tab");
    // One limit hit, with its window and reset.
    assert_eq!(r.hits().len(), 1);
    assert_eq!((r.hits()[0].window.as_str(), r.hits()[0].resets_at_s), ("seven_day_overage_included", Some(1_796_029_200)));
    // Read again: nothing new, and no open (a stat tells).
    let reads = r.reads;
    for p in &list {
        assert!(!r.read_file(p).unwrap());
    }
    assert_eq!(r.reads, reads);
}

/// A tiny deterministic generator (no crate): the synthetic set's shape.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

fn line(session: &str, id: &str, req: Option<&str>, at_ms: u64, entry: &str, t: Tokens) -> String {
    let req = req.map(|r| format!(",\"requestId\":\"{r}\"")).unwrap_or_default();
    let secs = at_ms / 1000;
    let ts = format!("2026-11-26T{:02}:{:02}:{:02}.{:03}Z", (secs / 3600) % 24, (secs / 60) % 60, secs % 60, at_ms % 1000);
    format!(
        "{{\"type\":\"assistant\",\"sessionId\":\"{session}\",\"entrypoint\":\"{entry}\",\"timestamp\":\"{ts}\"{req},\"message\":{{\"id\":\"{id}\",\"model\":\"claude-opus-5-5\",\"content\":[{{\"type\":\"text\",\"text\":\"[made-up]\"}}],\"usage\":{{\"input_tokens\":{},\"output_tokens\":{},\"cache_creation_input_tokens\":{},\"cache_read_input_tokens\":{},\"cache_creation\":{{\"ephemeral_5m_input_tokens\":{},\"ephemeral_1h_input_tokens\":{}}}}}}}}}\n",
        t.input,
        t.output,
        t.cache_write_5m + t.cache_write_1h,
        t.cache_read,
        t.cache_write_5m,
        t.cache_write_1h
    )
}

/// 10 000 messages, each split over 1 to 4 records (output growing in some, the last the largest),
/// with a user line between some: the file's bytes and the expected totals.
fn synthetic(session: &str, n: usize, seed: u64) -> (Vec<u8>, [u64; 4]) {
    let mut g = Lcg(seed);
    let (mut out, mut want) = (Vec::new(), [0u64; 4]);
    for i in 0..n {
        let t = Tokens { input: g.next(50), output: 0, cache_write_5m: g.next(3000), cache_write_1h: g.next(2) * 500, cache_read: g.next(90_000) };
        let records = 1 + g.next(4) as usize;
        let grows = g.next(10) == 0;
        let last_out = 1 + g.next(4000);
        let id = format!("msg_{seed}_{i}");
        let req = (i % 97 != 0).then(|| format!("req_{seed}_{i}"));
        for k in 0..records {
            let out_k = if grows && k + 1 < records { last_out / (records - k) as u64 } else { last_out };
            out.extend_from_slice(line(session, &id, req.as_deref(), 36_000_000 + i as u64 * 50 + k as u64, "cli", Tokens { output: out_k, ..t }).as_bytes());
        }
        if i % 13 == 0 {
            out.extend_from_slice(format!("{{\"type\":\"user\",\"sessionId\":\"{session}\",\"message\":{{\"content\":\"[made-up prompt]\"}}}}\n").as_bytes());
        }
        want = [want[0] + t.input, want[1] + last_out, want[2] + t.cache_write_5m + t.cache_write_1h, want[3] + t.cache_read];
    }
    (out, want)
}

#[test]
fn ten_thousand_split_messages_written_in_torn_pieces_count_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let (bytes, want) = synthetic("syn", 10_000, 7);
    std::fs::write(&path, b"").unwrap();
    let mut r = reader();
    let mut g = Lcg(99);
    let mut at = 0;
    // Appended in pieces of any size, so lines are cut anywhere; read after each.
    while at < bytes.len() {
        let n = (1 + g.next(200_000) as usize).min(bytes.len() - at);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&bytes[at..at + n]).unwrap();
        at += n;
        r.read_file(&path).unwrap();
    }
    assert_eq!(totals(r.events(), None), want, "0 double counts, 0 lost");
}

#[test]
fn a_torn_last_line_is_never_counted_until_it_is_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.jsonl");
    let l = line("c", "msg_1", Some("req_1"), 1_000, "cli", Tokens { input: 1, output: 5, ..Default::default() });
    let (head, tail) = l.as_bytes().split_at(l.len() / 2);
    std::fs::write(&path, head).unwrap();
    let mut r = reader();
    r.read_file(&path).unwrap();
    assert!(r.events().is_empty(), "half a record");
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&tail[..tail.len() - 1]).unwrap();
    r.read_file(&path).unwrap();
    assert!(r.events().is_empty(), "all but its newline");
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"\n").unwrap();
    r.read_file(&path).unwrap();
    assert_eq!(totals(r.events(), None), [1, 5, 0, 0]);
}

#[test]
fn a_file_moved_mid_tail_is_read_on_by_its_identity() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("wt").join("c.jsonl"), dir.path().join("main").join("c.jsonl"));
    std::fs::create_dir_all(a.parent().unwrap()).unwrap();
    std::fs::create_dir_all(b.parent().unwrap()).unwrap();
    let (bytes, want) = synthetic("mv", 6_000, 3);
    let half = memchr::memrchr(b'\n', &bytes[..bytes.len() / 2]).unwrap() + 1;
    std::fs::write(&a, &bytes[..half]).unwrap();
    let mut r = reader();
    r.read_file(&a).unwrap();
    let read_before = r.bytes;
    std::fs::rename(&a, &b).unwrap();
    std::fs::OpenOptions::new().append(true).open(&b).unwrap().write_all(&bytes[half..]).unwrap();
    r.read_file(&b).unwrap();
    assert_eq!(r.bytes - read_before, (bytes.len() - half) as u64, "only what came after the move");
    assert_eq!(totals(r.events(), None), want);
    assert_eq!(r.files(), 1);
}

#[test]
fn a_relaunch_reads_only_the_new_bytes_and_a_message_split_across_the_offset_counts_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.jsonl");
    let first = line("c", "msg_s", Some("req_s"), 1_000, "cli", Tokens { input: 3, output: 35, cache_read: 100, ..Default::default() });
    let later = line("c", "msg_s", Some("req_s"), 1_200, "cli", Tokens { input: 3, output: 1_290, cache_read: 100, ..Default::default() });
    let other = line("c", "msg_t", Some("req_t"), 2_000, "cli", Tokens { input: 1, output: 1, ..Default::default() });
    std::fs::write(&path, &first).unwrap();
    let (state, _) = (tempfile::tempdir().unwrap(), ());
    let (mut db, _) = Db::open(state.path(), system_clock()).unwrap();
    let mut r = reader();
    r.read_file(&path).unwrap();
    buckets::flush(&mut db, &std::mem::take(&mut r.pending)).unwrap();
    drop(r);
    // The message's later record, and another, after the stop.
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{later}{other}").as_bytes()).unwrap();
    let mut r = reader();
    r.restore(buckets::load(&mut db, 0).unwrap());
    r.read_file(&path).unwrap();
    assert_eq!(r.bytes, (later.len() + other.len()) as u64, "only the new bytes");
    assert_eq!(totals(r.events(), None), [3 + 1, 1_290 + 1, 0, 100], "the split message once, with its largest output");
}

#[test]
fn a_crash_between_the_counts_and_the_offsets_counts_nothing_twice_and_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.jsonl");
    let (bytes, want) = synthetic("k", 2_000, 11);
    let half = memchr::memrchr(b'\n', &bytes[..bytes.len() / 2]).unwrap() + 1;
    std::fs::write(&path, &bytes[..half]).unwrap();
    let state = tempfile::tempdir().unwrap();
    let (mut db, _) = Db::open(state.path(), system_clock()).unwrap();
    let mut r = reader();
    r.read_file(&path).unwrap();
    buckets::flush(&mut db, &std::mem::take(&mut r.pending)).unwrap();
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&bytes[half..]).unwrap();
    r.read_file(&path).unwrap();
    // Killed between the counts and the offsets of the second write: the transaction rolls back.
    assert!(buckets::flush_with(&mut db, &std::mem::take(&mut r.pending), true).is_err());
    drop(r);
    let mut r = reader();
    r.restore(buckets::load(&mut db, 0).unwrap());
    r.read_file(&path).unwrap();
    assert_eq!(totals(r.events(), None), want);
}

/// The live path: a linked tab's transcript read by the Spy's tail, its usage counted from the
/// tail's batch with no read here; a big file whose first tail read took only its end is read here
/// once, from where it was.
#[test]
fn the_spys_tail_feeds_the_reader_without_a_second_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("{MAIN}.jsonl"));
    std::fs::write(&path, fixture("usage-split-records.jsonl")).unwrap();
    let mut tail = Tail::new(path.clone(), MAIN);
    let mut r = reader();
    let feed = |tail: &mut Tail, r: &mut Reader| {
        let b = tail.read().unwrap();
        r.spy_batch(SpyUsage { path: tail.path().to_path_buf(), identity: tail.identity(), span: b.usage_span, restarted: b.restarted, records: b.usage }).unwrap();
    };
    feed(&mut tail, &mut r);
    assert_eq!(totals(r.events(), Some(MAIN)), [12, 1_775, 13_200, 78_900]);
    assert_eq!((r.reads, r.bytes), (0, 0), "no read of its own");
    assert!(tail.usage_parsed > 0);
    // More, appended: through the tail again.
    let more = line(MAIN, "msg_more", Some("req_more"), 1, "cli", Tokens { input: 1, output: 2, ..Default::default() });
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(more.as_bytes()).unwrap();
    feed(&mut tail, &mut r);
    assert_eq!(totals(r.events(), Some(MAIN)), [13, 1_777, 13_200, 78_900]);
    assert_eq!(r.reads, 0);
    assert_eq!(r.read_to(&path), Some(std::fs::metadata(&path).unwrap().len()), "its offset follows the tail's");
    // A line the tail reads in two halves: counted once it is whole, still with no read here.
    let torn = line(MAIN, "msg_torn", Some("req_torn"), 1, "cli", Tokens { input: 5, ..Default::default() });
    let (a, b) = torn.as_bytes().split_at(40);
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(a).unwrap();
    feed(&mut tail, &mut r);
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b).unwrap();
    feed(&mut tail, &mut r);
    assert_eq!(totals(r.events(), Some(MAIN)), [18, 1_777, 13_200, 78_900]);
    assert_eq!(r.reads, 0, "the torn line's batch starts where the reader is");

    // A file bigger than the tail's first read: its head is read here, once.
    let big = dir.path().join("big.jsonl");
    let (bytes, want) = synthetic("big", 40_000, 5);
    assert!(bytes.len() as u64 > FIRST_READ_MAX, "{} bytes", bytes.len());
    std::fs::write(&big, &bytes).unwrap();
    let mut tail = Tail::new(big.clone(), "big");
    let mut r = reader();
    feed(&mut tail, &mut r);
    assert_eq!(r.reads, 1, "the head the tail skipped");
    assert_eq!(totals(r.events(), None), want);
    let more = line("big", "msg_end", None, 1, "cli", Tokens { output: 9, ..Default::default() });
    std::fs::OpenOptions::new().append(true).open(&big).unwrap().write_all(more.as_bytes()).unwrap();
    feed(&mut tail, &mut r);
    assert_eq!(r.reads, 1, "then the tail's alone");
    assert_eq!(totals(r.events(), None)[1], want[1] + 9);
}

#[test]
fn a_forks_copies_of_its_parents_messages_count_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (parent, child) = (dir.path().join("p.jsonl"), dir.path().join("f.jsonl"));
    let m = |s: &str| line(s, "msg_p", Some("req_p"), 1_000, "cli", Tokens { input: 4, output: 40, ..Default::default() });
    std::fs::write(&parent, m("parent")).unwrap();
    let fork = "{\"type\":\"derived-from\",\"sessionId\":\"child\",\"sessions\":[{\"type\":\"claude_code_session\",\"id\":\"parent\",\"via\":\"fork\"}]}\n";
    let own = line("child", "msg_c", Some("req_c"), 2_000, "cli", Tokens { input: 1, output: 1, ..Default::default() });
    std::fs::write(&child, format!("{fork}{}{own}", m("child"))).unwrap();
    // Either order.
    for order in [[&parent, &child], [&child, &parent]] {
        let mut r = reader();
        for p in order {
            r.read_file(p).unwrap();
        }
        assert_eq!(totals(r.events(), None), [5, 41, 0, 0], "{order:?}");
    }
    // Two unrelated conversations with the same ids (never seen, but never merged): both count.
    let other = dir.path().join("o.jsonl");
    std::fs::write(&other, m("stranger")).unwrap();
    let mut r = reader();
    r.read_file(&parent).unwrap();
    r.read_file(&other).unwrap();
    assert_eq!(totals(r.events(), None), [8, 80, 0, 0]);
}

#[test]
fn old_events_go_to_the_buckets_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.jsonl");
    let old = line("c", "msg_o", None, 1_000, "cli", Tokens { input: 7, ..Default::default() });
    let new = line("c", "msg_n", None, 46_800_000, "cli", Tokens { input: 2, ..Default::default() });
    std::fs::write(&path, format!("{old}{new}")).unwrap();
    let mut r = reader();
    r.keep_from_ms = kaava_supervisor::agents::claude::clock::parse("2026-11-26T12:00:00.000Z").unwrap();
    r.read_file(&path).unwrap();
    assert_eq!(totals(r.events(), None), [2, 0, 0, 0], "in memory: the last day only");
    let in_buckets: u64 = r.pending.buckets.values().map(|t| t.input).sum();
    assert_eq!(in_buckets, 9, "both in the buckets");
    let by_minute: HashMap<i64, u64> = r.pending.buckets.iter().map(|(k, t)| (k.minute, t.input)).collect();
    assert_eq!(by_minute.get(&(kaava_supervisor::agents::claude::clock::parse("2026-11-26T00:00:01.000Z").unwrap() as i64 / 60_000)), Some(&7));
}

/// The one `projects/` watch: a transcript the Spy doesn't read wakes it, named; the Spy's own
/// (a linked tab's, its subagents'), a tool result or a meta file never does. Every wait bounded.
#[test]
fn the_projects_watch_names_only_the_transcripts_the_spy_does_not_read() {
    use kaava_supervisor::usage::reader::ProjectsWatch;
    use std::{
        collections::HashSet,
        sync::{Arc, Mutex, mpsc},
        time::Duration,
    };
    let dir = tempfile::tempdir().unwrap();
    let projects = projects_with_fixtures(dir.path());
    let folder = projects.join("C--Users-USER-scratch-u");
    let tracked = Arc::new(Mutex::new(HashSet::from([MAIN.to_owned()])));
    let changed = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let w = ProjectsWatch::start(&projects, Arc::clone(&tracked), Arc::clone(&changed), Default::default(), Duration::from_secs(2), move |bits| {
        let _ = tx.lock().unwrap().send(bits);
    })
    .unwrap();
    let append = |p: PathBuf| std::fs::OpenOptions::new().append(true).open(p).unwrap().write_all(b"\n").unwrap();
    // Ignored: the linked tab's transcript, its subagent's, a tool result, a meta file.
    append(folder.join(format!("{MAIN}.jsonl")));
    append(folder.join(MAIN).join("subagents").join("agent-a3f09c2d7b81e4650.jsonl"));
    append(folder.join(MAIN).join("tool-results").join("t.jsonl"));
    append(folder.join(MAIN).join("subagents").join("agent-a3f09c2d7b81e4650.meta.json"));
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "nothing the Spy reads, or that is no transcript, wakes it");
    assert!(changed.lock().unwrap().is_empty());
    // A plugin's transcript: named.
    append(folder.join("0b6f1c8e-sdk.jsonl"));
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap() & 1, 1);
    assert_eq!(changed.lock().unwrap().keys().cloned().collect::<HashSet<_>>(), HashSet::from([r"C--Users-USER-scratch-u\0b6f1c8e-sdk.jsonl".to_owned()]));
    // The tab ended: its transcript is the watch's again.
    tracked.lock().unwrap().clear();
    append(folder.join(format!("{MAIN}.jsonl")));
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap() & 1, 1);
    assert!(changed.lock().unwrap().contains_key(&format!(r"C--Users-USER-scratch-u\{MAIN}.jsonl")));
    let (events, kept) = w.counts();
    assert!(events > kept && kept >= 2, "{events} events, {kept} kept");
    drop(w);
    // Dropped: its handle is gone, so the folder can be removed.
    std::fs::remove_dir_all(&projects).expect("no handle left on projects/");
}

#[test]
fn the_first_scan_takes_the_last_eight_days_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let projects = projects_with_fixtures(dir.path());
    let folder = projects.join("C--Users-USER-scratch-u");
    let now = SystemTime::now();
    let set = |name: &str, ago_s: u64| {
        let f = std::fs::OpenOptions::new().append(true).open(folder.join(name)).unwrap();
        f.set_modified(now - std::time::Duration::from_secs(ago_s)).unwrap();
    };
    set(&format!("{MAIN}.jsonl"), 60);
    set("0b6f1c8e-sdk.jsonl", 10);
    set("agent-a77e0c13b9d2f4a1.jsonl", 8 * 24 * 3600 + 60); // older than 8 days: not scanned
    set("8d0b7e52-1c94-4a3f-b6e2-5f9a0c3d1e74.jsonl", 3600);
    let names: Vec<String> = scan_list(&projects, now).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 4, "{names:?}");
    assert!(!names.contains(&"agent-a77e0c13b9d2f4a1.jsonl".to_owned()));
    let pos = |n: &str| names.iter().position(|x| x == n).unwrap();
    assert!(pos("0b6f1c8e-sdk.jsonl") < pos(&format!("{MAIN}.jsonl")) && pos(&format!("{MAIN}.jsonl")) < pos("8d0b7e52-1c94-4a3f-b6e2-5f9a0c3d1e74.jsonl"), "newest first: {names:?}");
}
