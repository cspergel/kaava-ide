//! Several launchers starting the supervisor of one state directory at the same moment.
//!
//! Its own test binary: it counts this process's `kaava-supervisor` children, which tests running
//! in parallel in the same binary would add to.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Barrier},
    time::{Duration, Instant},
};

use common::{Client, live_children};
use kaava_ipc::{
    ClientMsg, ServerMsg, endpoint,
    launcher::{DEFAULT_READY_TIMEOUT, ensure_supervisor},
};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const LAUNCHERS: usize = 4;

/// Never leave an orphaned supervisor behind, even when an assertion fails.
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", &self.0).stdin(Stdio::null()).output();
    }
}

fn supervisors() -> Vec<u32> {
    live_children().into_iter().filter(|(_, name)| name.eq_ignore_ascii_case("kaava-supervisor.exe")).map(|(pid, _)| pid).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_launches_end_with_exactly_one_reachable_supervisor() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());

    let barrier = Arc::new(Barrier::new(LAUNCHERS));
    let launchers: Vec<_> = (0..LAUNCHERS)
        .map(|_| {
            let (state, barrier) = (state.path().to_path_buf(), Arc::clone(&barrier));
            std::thread::spawn(move || {
                barrier.wait();
                ensure_supervisor(&state, Path::new(EXE), DEFAULT_READY_TIMEOUT)
            })
        })
        .collect();
    let results: Vec<_> = launchers.into_iter().map(|l| l.join().unwrap()).collect();
    let ep = results[0].clone().expect("supervisor starts");
    for r in &results {
        assert_eq!(r, &Ok(ep.clone()), "every launcher must get the same supervisor");
    }

    // The losers exit at once ("already running"); only the winner stays.
    let deadline = Instant::now() + Duration::from_secs(10);
    while supervisors() != [ep.pid] {
        assert!(Instant::now() < deadline, "expected only supervisor {}, found {:?}", ep.pid, supervisors());
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(endpoint::read_live(state.path()), Some(ep.clone()));
    let mut c = Client::connect(ep.port, &ep.token).await;
    c.send(&ClientMsg::List).await;
    c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
    c.close().await;

    let log = std::fs::read_to_string(state.path().join("supervisor.log")).unwrap();
    assert_eq!(log.matches("listening on").count(), 1, "exactly one supervisor may serve: {log}");
    assert!(!log.contains("not serving"), "no supervisor may be left waiting for the lock: {log}");
}
