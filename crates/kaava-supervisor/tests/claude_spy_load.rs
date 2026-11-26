//! The Spy's cost under a scripted load (gate A1's shape, small): three Claude sessions in one
//! project folder, each with two subagents writing a tool call every 100 ms and a lead call every
//! 500 ms, and another program writing new transcripts into the same folder all the while. The
//! sessions share one folder watch; the other program's files wake nothing; counts and calls are
//! sent at most once a second per session; a state change is sent at once. Every wait is bounded.
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use kaava_ipc::{ChildState, SpyState};
use kaava_supervisor::agents::claude::{
    folder,
    spy_watch::{MINOR_EVERY, SpyWatch},
};

const CONVS: [&str; 3] = ["11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222", "33333333-3333-4333-8333-333333333333"];

fn append(path: &Path, text: &str) {
    std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

fn call(conv: &str, id: &str, agent: Option<&str>) -> String {
    let side = agent.map_or(String::new(), |a| format!(",\"isSidechain\":true,\"agentId\":\"{a}\""));
    format!(
        "{{\"type\":\"assistant\",\"sessionId\":\"{conv}\"{side},\"timestamp\":\"2026-11-26T01:00:00.000Z\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"Read\",\"input\":{{\"file_path\":\"C:\\\\w\\\\{id}.ts\"}}}}]}}}}\n\
         {{\"type\":\"user\",\"sessionId\":\"{conv}\"{side},\"timestamp\":\"2026-11-26T01:00:00.100Z\",\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"{id}\",\"is_error\":false,\"content\":\"x\"}}]}}}}\n"
    )
}

fn meta(agent: &str, finished: bool) -> String {
    format!("{{\"agentType\":\"general-purpose\",\"description\":\"Job {agent}\",\"toolUseId\":\"toolu_{agent}\",\"spawnDepth\":1{}}}", if finished { ",\"finished\":true" } else { "" })
}

struct Load {
    _dir: tempfile::TempDir,
    claude: PathBuf,
    cwd: String,
    project: PathBuf,
}

impl Load {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join("claude");
        let cwd = dir.path().join("work").to_string_lossy().into_owned();
        let project = claude.join("projects").join(folder::encode(&cwd));
        for conv in CONVS {
            let subs = project.join(conv).join("subagents");
            std::fs::create_dir_all(&subs).unwrap();
            append(&project.join(format!("{conv}.jsonl")), &call(conv, &format!("l0{}", &conv[..2]), None));
            for a in ["a", "b"] {
                let agent = format!("{a}{}", &conv[..2]);
                std::fs::write(subs.join(format!("agent-{agent}.meta.json")), meta(&agent, false)).unwrap();
                append(&subs.join(format!("agent-{agent}.jsonl")), &call(conv, &format!("{agent}-0"), Some(&agent)));
            }
        }
        Load { _dir: dir, claude, cwd, project }
    }
}

type Seen = Arc<Mutex<Vec<(u32, Instant, SpyState)>>>;

fn watch(l: &Load) -> (Arc<SpyWatch>, Seen, mpsc::Receiver<()>) {
    let seen: Seen = Arc::default();
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let s2 = Arc::clone(&seen);
    let w = SpyWatch::new(Box::new(move |id, state| {
        s2.lock().unwrap().push((id, Instant::now(), state));
        let _ = tx.lock().unwrap().send(());
    }));
    for (i, conv) in CONVS.iter().enumerate() {
        w.follow(i as u32 + 1, &l.claude, conv, Some(l.cwd.clone()), None);
    }
    (w, seen, rx)
}

/// Waits (at most `limit`) until `pred` holds over what was sent.
fn wait_for(seen: &Seen, rx: &mpsc::Receiver<()>, limit: Duration, pred: impl Fn(&[(u32, Instant, SpyState)]) -> bool) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if pred(&seen.lock().unwrap()) {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let _ = rx.recv_timeout(left.min(Duration::from_millis(50)));
    }
}

fn noise(project: &Path, n: usize, tag: &str) {
    for i in 0..n {
        std::fs::write(project.join(format!("agent-{tag}{i:05x}.jsonl")), "{\"type\":\"queue-operation\",\"operation\":\"enqueue\",\"sessionId\":\"00000000-0000-4000-8000-000000000000\"}\n").unwrap();
    }
}

#[test]
fn the_spys_cost_under_a_scripted_load() {
    let l = Load::new();
    let (w, seen, rx) = watch(&l);
    assert!(wait_for(&seen, &rx, Duration::from_secs(10), |s| (1..=3).all(|id| s.iter().any(|(i, _, st)| *i == id && st.children.len() == 2))), "the first states");
    std::thread::sleep(Duration::from_millis(600));
    // One folder watch for the three sessions.
    assert_eq!(w.watches(), 1, "a watch per session, not per folder");

    // Another program's files in the same folder wake nothing: no read, no message.
    let (reads0, sends0) = w.counts();
    let files0 = w.reads();
    noise(&l.project, 60, "n");
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(w.counts(), (reads0, sends0), "the plugin's files woke a read or a message");
    assert_eq!(w.reads(), files0);

    // The load: every subagent a call every 100 ms, every lead one every 500 ms, the noise on.
    let stop = Arc::new(AtomicBool::new(false));
    let writer = {
        let (stop, project) = (Arc::clone(&stop), l.project.clone());
        std::thread::spawn(move || {
            let mut n = 0u32;
            while !stop.load(Ordering::SeqCst) {
                n += 1;
                for conv in CONVS {
                    let subs = project.join(conv).join("subagents");
                    for a in ["a", "b"] {
                        let agent = format!("{a}{}", &conv[..2]);
                        append(&subs.join(format!("agent-{agent}.jsonl")), &call(conv, &format!("{agent}-{n}"), Some(&agent)));
                    }
                    if n.is_multiple_of(5) {
                        append(&project.join(format!("{conv}.jsonl")), &call(conv, &format!("l{n}{}", &conv[..2]), None));
                    }
                }
                noise(&project, 1, &format!("w{n}"));
                std::thread::sleep(Duration::from_millis(100));
            }
        })
    };
    let (start, before) = (Instant::now(), seen.lock().unwrap().len());
    std::thread::sleep(Duration::from_secs(4));
    let took = start.elapsed();
    let during: Vec<(u32, Instant)> = seen.lock().unwrap()[before..].iter().map(|(i, at, _)| (*i, *at)).collect();
    let (reads1, _) = w.counts();
    for id in 1..=3 {
        let n = during.iter().filter(|(i, _)| *i == id).count();
        let allowed = (took.as_secs_f64() / MINOR_EVERY.as_secs_f64()).ceil() as usize + 1;
        assert!(n >= 2, "session {id}: {n} messages in {took:?}: the calls were not sent at all");
        assert!(n <= allowed, "session {id}: {n} messages in {took:?} (counts and calls: once a second, {allowed} at most)");
    }
    // Reads: about 2 a second per session (a lead call every 500 ms, the children's paced to 1 s).
    let reads = reads1 - reads0;
    eprintln!("load: {took:?}: messages per session {:?}, reads {reads} in all", (1..=3).map(|id| during.iter().filter(|(i, _)| *i == id).count()).collect::<Vec<_>>());
    assert!(reads as f64 <= 3.0 * 2.5 * took.as_secs_f64() + 6.0, "{reads} reads in {took:?} (a lead call every 500 ms, the children's paced to 1 s)");

    // A state change goes at once, the load still on.
    let done_at = Instant::now();
    std::fs::write(l.project.join(CONVS[0]).join("subagents").join("agent-a11.meta.json.tmp"), meta("a11", true)).unwrap();
    std::fs::rename(l.project.join(CONVS[0]).join("subagents").join("agent-a11.meta.json.tmp"), l.project.join(CONVS[0]).join("subagents").join("agent-a11.meta.json")).unwrap();
    let ok = wait_for(&seen, &rx, Duration::from_secs(5), |s| s.iter().any(|(i, at, st)| *i == 1 && *at >= done_at && st.children.iter().any(|c| c.id == "a11" && c.state == ChildState::Done)));
    let latency = done_at.elapsed();
    stop.store(true, Ordering::SeqCst);
    writer.join().unwrap();
    assert!(ok, "the finish never came");
    eprintln!("load: a finish sent in {latency:?}");
    assert!(latency < Duration::from_millis(800), "a state change held back like a count: {latency:?}");
    w.stop();
}
