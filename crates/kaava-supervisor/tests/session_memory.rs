//! What one busy session costs the supervisor in memory: its terminal engine (hot and cold
//! history), its raw scrollback and everything else a session holds, after a long flood through
//! the real path (ConPTY, the reader thread, the coalescer, `Session::send`).
//!
//! Gate G4 of docs/plans/2026-11-23-headless-vt.md: one busy session at 120x30 ≤ 4 MiB (engine +
//! cold + raw ring), and an idle session ≤ 0.5 MiB. The engine's part (its hot and cold history) is
//! printed: the plan's design is about 2.5 MiB (`HOT_BUDGET` 1.5 MiB, `COLD_CAP` 1 MiB). Ignored
//! (it floods for a few seconds); run it in release: `cargo test --release -p kaava-supervisor
//! --test session_memory -- --ignored --nocapture`.
//!
//! The allocator here counts every thread's allocations (the session's are made on its reader and
//! timer threads), so this binary holds this one test only.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicIsize, Ordering},
    time::{Duration, Instant},
};

use kaava_ipc::Program;
use kaava_supervisor::{pty::SpawnSpec, session::SessionManager};

struct Counting;

static LIVE: AtomicIsize = AtomicIsize::new(0);

// SAFETY: every call is forwarded unchanged to the system allocator; only a counter is updated.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LIVE.fetch_add(new_size as isize - layout.size() as isize, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

const MIB: f64 = 1024.0 * 1024.0;
/// The raw scrollback the supervisor keeps per session (`main.rs`).
const RAW_RING: usize = 512 * 1024;
const LINES: u64 = 20_000;

/// Runs `kaava-test-flood <lines>` at 120x30 to its end; returns the session's id, the bytes it
/// wrote and the bytes the supervisor's heap grew by meanwhile.
fn flood(m: &SessionManager, lines: u64) -> (u32, u64, isize) {
    let spec = SpawnSpec {
        program: env!("CARGO_BIN_EXE_kaava-test-flood").into(),
        args: vec![lines.to_string()],
        cwd: std::env::temp_dir(),
        cols: 120,
        rows: 30,
        env: None,
        restored: false,
    };
    let before = LIVE.load(Ordering::SeqCst);
    let id = m.spawn(Program::Shell, spec).expect("spawn").session_id;
    let deadline = Instant::now() + Duration::from_secs(120);
    while m.is_alive(id) {
        assert!(Instant::now() < deadline, "the flood did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
    let line = "kaava-flood 0000000000 the quick brown fox jumps over the lazy dog\r\n".len() as u64;
    let produced = m.output_bytes(id).unwrap();
    assert!(produced >= lines * line, "only {produced} bytes came");
    (id, produced, LIVE.load(Ordering::SeqCst) - before)
}

#[test]
#[ignore = "floods for a few seconds; run in release"]
fn a_long_session_stays_within_its_memory_budget() {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
    let m = SessionManager::new(RAW_RING);
    // What a session costs with next to no output (its console, threads, buffers, an empty
    // engine), then one that wrote 20 000 lines: the difference is what its history costs.
    let (_, _, idle) = flood(&m, 10);
    let (id, produced, busy) = flood(&m, LINES);
    let raw = m.attach(id).unwrap().snapshot().len();
    let history = busy - idle - raw as isize;
    println!(
        "a session with 10 lines holds {:.2} MiB; with {LINES} ({:.1} MiB of output) {:.2} MiB: {:.2} MiB of raw scrollback, {:.2} MiB more in the engine",
        idle as f64 / MIB,
        produced as f64 / MIB,
        busy as f64 / MIB,
        raw as f64 / MIB,
        history as f64 / MIB
    );
    assert!(raw <= RAW_RING);
    assert!(idle as f64 <= 0.5 * MIB, "G4: an idle session holds {:.2} MiB", idle as f64 / MIB);
    assert!(busy as f64 <= 4.0 * MIB, "G4: one busy session holds {:.2} MiB", busy as f64 / MIB);
    m.kill_all();
}
