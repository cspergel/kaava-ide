//! SM1's micro-benchmark (`smart40`'s supervisor +0.15 over `smart4` on 2026-11-30, its wakeups
//! level: more work per wakeup, not more wakeups): a Spy pass after one child of a lead's 4 or 40
//! wrote a call, counted in heap allocations on this thread. The pass is what the watch does for a
//! session: the read the notice named, the state as kept, and its comparison with the one sent.
//! Its work is to grow with the children that changed, not with the children there are.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    collections::HashSet,
    io::Write,
};

use kaava_supervisor::agents::claude::{
    folder,
    spy_watch::{Reader, hint},
};

/// Counts this thread's allocations (each test thread its own count).
struct Counting;

thread_local! {
    static ALLOCS: Cell<u64> = const { Cell::new(0) };
}

// SAFETY: every call goes to the system allocator as it came; the count is a thread-local cell.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = ALLOCS.try_with(|c| c.set(c.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn allocs() -> u64 {
    ALLOCS.with(Cell::get)
}

fn call(id: &str, agent: Option<&str>) -> String {
    let side = agent.map_or(String::new(), |a| format!(r#","isSidechain":true,"agentId":"{a}""#));
    format!("{{\"type\":\"assistant\",\"sessionId\":\"c\"{side},\"timestamp\":\"2026-11-26T01:00:00.000Z\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"{id}\",\"name\":\"Read\",\"input\":{{\"file_path\":\"C:\\\\w\\\\{id}.ts\"}}}}]}}}}\n")
}

/// A lead with `n` background subagents (as `kaava-loadgen --subagents n` writes them), read once.
struct Lead {
    _dir: tempfile::TempDir,
    subs: std::path::PathBuf,
    reader: Reader,
}

fn lead(n: usize) -> Lead {
    let dir = tempfile::tempdir().unwrap();
    let cwd = r"C:\work\App";
    let project = dir.path().join("projects").join(folder::encode(cwd));
    let subs = project.join("c").join("subagents");
    std::fs::create_dir_all(&subs).unwrap();
    std::fs::write(project.join("c.jsonl"), call("l0", None)).unwrap();
    for k in 0..n {
        let a = format!("a{k:02}");
        let meta = format!(r#"{{"agentType":"general-purpose","description":"Made-up background work","toolUseId":"toolu_{a}","spawnDepth":1,"model":"loadgen"}}"#);
        std::fs::write(subs.join(format!("agent-{a}.meta.json")), meta).unwrap();
        std::fs::write(subs.join(format!("agent-{a}.jsonl")), call(&format!("{a}-0"), Some(&a))).unwrap();
    }
    let mut reader = Reader::new(dir.path(), "c", Some(cwd.into()), None);
    reader.refresh_hinted(hint::ALL, &HashSet::new());
    assert_eq!(reader.spy.current().children.len(), n);
    Lead { _dir: dir, subs, reader }
}

impl Lead {
    /// Child `a03` writes call `k`.
    fn one_child_writes(&self, k: usize) {
        let path = self.subs.join("agent-a03.jsonl");
        std::fs::OpenOptions::new().append(true).open(path).unwrap().write_all(call(&format!("a03-{k}"), Some("a03")).as_bytes()).unwrap();
    }
}

/// The fewest allocations of `rounds` passes (the least disturbed by the file system's own).
fn pass_allocs(l: &mut Lead, rounds: usize, mut pass: impl FnMut(&mut Reader)) -> u64 {
    let named: HashSet<String> = ["a03".to_owned()].into();
    let mut best = u64::MAX;
    for k in 1..=rounds {
        l.one_child_writes(k);
        let before = allocs();
        l.reader.refresh_hinted(hint::CHILD, &named);
        pass(&mut l.reader);
        best = best.min(allocs() - before);
    }
    best
}

#[test]
fn a_pass_after_one_of_40_children_wrote_costs_what_one_of_4_does() {
    let (mut four, mut forty) = (lead(4), lead(40));
    // The pass as the watch makes it while a count waits for MINOR_EVERY: the state kept, compared
    // with the one sent (a message, every 2 s at most, copies it once for the page).
    let kept = |l: &mut Lead| {
        let sent = l.reader.spy.current().clone();
        pass_allocs(l, 8, move |r| assert_ne!(*r.spy.current(), sent, "the child's call is in it"))
    };
    let (k4, k40) = (kept(&mut four), kept(&mut forty));
    assert!(k40 <= k4 + 4, "a pass with 40 children: {k40} allocations, with 4: {k4}");
    // What the pass cost before: the state built whole from every child, each time (the same
    // counter sees it grow with the children).
    let whole = |l: &mut Lead| pass_allocs(l, 8, |r| drop(r.spy.state()));
    let (w4, w40) = (whole(&mut four), whole(&mut forty));
    eprintln!("allocations a pass: kept {k4} (4 children), {k40} (40); built whole {w4} (4), {w40} (40)");
    assert!(w40 > w4 * 3, "the whole state's build: {w40} with 40 children, {w4} with 4");
    assert!(k40 * 4 < w40, "the kept state: {k40} allocations, the whole one {w40}");
}
