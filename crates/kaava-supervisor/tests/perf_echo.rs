//! The echo-latency benchmark against a real supervisor process: `kaava-echo-bench` (see its docs)
//! in the plan's budget scenario, 8 claude-like + 1 flood hidden sessions on the same connection as
//! the visible one. A benchmark, so ignored; it fails if the run fails or is over budget. Run:
//!
//!   cargo test -p kaava-supervisor --release --test perf_echo -- --ignored --nocapture
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use kaava_ipc::launcher::{DEFAULT_READY_TIMEOUT, ensure_supervisor};

const SUPERVISOR: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const BENCH: &str = env!("CARGO_BIN_EXE_kaava-echo-bench");
const LOADGEN: &str = env!("CARGO_BIN_EXE_kaava-loadgen");

/// Never leave the benchmark's supervisor behind, even when the run fails.
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(SUPERVISOR).arg("stop").env("KAAVA_STATE_DIR", &self.0).stdin(Stdio::null()).status();
    }
}

/// Runs the benchmark against a supervisor of its own; it fails if a gate does.
fn bench(args: &[&str]) {
    let state = tempfile::tempdir().unwrap();
    ensure_supervisor(state.path(), Path::new(SUPERVISOR), DEFAULT_READY_TIMEOUT).expect("supervisor starts");
    let _stop = StopOnDrop(state.path().to_path_buf());
    let status = Command::new(BENCH)
        .arg("--state-dir")
        .arg(state.path())
        .args(["--loadgen", LOADGEN])
        .args(args)
        .status()
        .expect("run kaava-echo-bench");
    assert!(status.success(), "kaava-echo-bench failed or was over budget ({status})");
}

/// The plan's scenario, with a client that keeps up. Measures the idle case first, which has a
/// gate of its own: a lone echo is never held for the coalescing timer.
#[test]
#[ignore = "benchmark: cargo test -p kaava-supervisor --release --test perf_echo -- --ignored --nocapture"]
fn keystroke_echo_latency_under_load() {
    bench(&["--scenario", "flood"]);
}

/// The same behind a UI that parses only 2 MiB/s and spends 30 µs on each message: slower than the
/// flood it is sent, so the supervisor must overrun the flood, not the visible session.
#[test]
#[ignore = "benchmark: cargo test -p kaava-supervisor --release --test perf_echo -- --ignored --nocapture"]
fn keystroke_echo_latency_behind_a_slow_client() {
    bench(&["--scenario", "flood", "--consume-mibps", "2", "--frame-cost-us", "30"]);
}
