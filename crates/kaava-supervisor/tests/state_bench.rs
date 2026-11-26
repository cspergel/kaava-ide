//! Gate E3's save times (Phase 1 plan; the bench the plan calls `kaava-state-bench`), as an ignored
//! test run by name in release:
//! `cargo test --release -p kaava-supervisor --test state_bench -- --ignored --nocapture`.
//!
//! - **Under the `sessions` lock** the saver settles the engine and takes its snapshot
//!   (`Session::save_snapshot`): timed here on a 160x45 engine holding a 10 000-line Claude-like
//!   session (≤ 2 ms), and on one whose flood has plain lines held back (≤ 7 ms).
//! - **Off the lock** the state thread compresses, seals and writes it in one transaction
//!   (`snapshots::store`): timed on a scratch `state.db` (≤ 3 ms median).
//!
//! Medians of 31 saves each. The echo half of E3 (echo latency while saving) is the harness's
//! `echo` case.
use std::time::{Duration, Instant};

use kaava_supervisor::{
    engine::Engine,
    state::{Db, records, snapshots, system_clock},
};

const UUID: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
const TIMES: usize = 31;

/// A Claude-like line: coloured, a glyph, a path, as the agents load writes them.
fn claude_line(i: usize) -> String {
    format!("\x1b[38;2;{};{};200m\u{23fa}\x1b[0m \x1b[1mRead\x1b[0m(src/state/session_{:03}.rs) \x1b[2m· line {i} of the session, {} tokens\x1b[0m\r\n", i % 256, (i * 7) % 256, i % 97, i * 13)
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

/// What `Session::save_snapshot` does under the lock.
fn take(e: &mut Engine) -> snapshots::Snapshot {
    e.settle();
    let mut stream = Vec::with_capacity(64 * 1024);
    e.snapshot(&mut stream);
    snapshots::Snapshot { stream, cols: 160, rows: 45, stream_offset: 1, kitty_flags: 0, alt_screen: false, width_table: kaava_supervisor::engine::width::TABLE_VERSION }
}

#[test]
#[ignore = "a bench: run by name in release"]
fn e3_save_times() {
    // A 10 000-line Claude-like session.
    let mut claude = Engine::new(160, 45);
    let text: String = (0..10_000).map(claude_line).collect();
    claude.feed(text.as_bytes());
    let under: Vec<Duration> = (0..TIMES)
        .map(|_| {
            let t = Instant::now();
            let s = take(&mut claude);
            let d = t.elapsed();
            std::hint::black_box(s);
            d
        })
        .collect();

    // A flood tab: plain lines held back (feed_deferred), settled by the save.
    let flood_line = |i: usize| format!("{i:08} the quick brown fox jumps over the lazy dog, again and again, a flood of plain text\r\n");
    let mut flood = Engine::new(160, 45);
    let mut under_flood = Vec::new();
    let mut held = Vec::new();
    for round in 0..TIMES {
        let chunk: String = (round * 2_000..(round + 1) * 2_000).map(flood_line).collect();
        flood.feed_deferred(chunk.as_bytes());
        held.push(flood.held_bytes());
        let t = Instant::now();
        let s = take(&mut flood);
        under_flood.push(t.elapsed());
        std::hint::black_box(s);
    }

    // Off the lock: compress, seal, write.
    let dir = tempfile::tempdir().unwrap();
    let (mut db, _) = Db::open(dir.path(), system_clock()).unwrap();
    let s = records::NewSession { uuid: UUID.into(), run_id: "bench".into(), program: kaava_ipc::Program::Shell, cwd: r"C:\bench".into(), cols: 160, rows: 45, cmdline: "pwsh".into() };
    records::session_spawned(&mut db, &s).unwrap();
    let snap = take(&mut claude);
    let mut stored = 0;
    let off: Vec<Duration> = (0..TIMES)
        .map(|i| {
            let snap = snapshots::Snapshot { stream_offset: i as u64, ..snap.clone() };
            let t = Instant::now();
            let saved = snapshots::store(&mut db, UUID, &snap).unwrap();
            let d = t.elapsed();
            assert!(saved.written);
            stored = saved.stored;
            d
        })
        .collect();

    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let max = |v: &[Duration]| v.iter().max().copied().unwrap();
    println!("E3 under the lock, 10 000-line Claude-like: median {:.3} ms, max {:.3} ms (snapshot {} bytes)", ms(median(under.clone())), ms(max(&under)), snap.stream.len());
    println!("E3 under the lock, a flood tab holding lines back: median {:.3} ms, max {:.3} ms (held {} to {} bytes)", ms(median(under_flood.clone())), ms(max(&under_flood)), held.iter().min().unwrap(), held.iter().max().unwrap());
    println!("E3 off the lock (zstd + GCM + SQLite): median {:.3} ms, max {:.3} ms (stored {stored} bytes)", ms(median(off.clone())), ms(max(&off)));
    assert!(held.iter().any(|&h| h > 0), "the flood held no lines back: the case does not test what it says");
    assert!(median(under) <= Duration::from_millis(2), "E3: under the lock over 2 ms");
    assert!(median(under_flood) <= Duration::from_millis(7), "E3: a flood tab under the lock over 7 ms");
    assert!(median(off) <= Duration::from_millis(3), "E3: off the lock over 3 ms");
}
