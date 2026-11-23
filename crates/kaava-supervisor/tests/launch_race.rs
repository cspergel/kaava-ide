//! Launchers whose supervisor loses to one that is already serving: several launching at the same
//! moment, or one that cannot read the live endpoint file.
//!
//! Its own test binary: the tests count this process's `kaava-supervisor` children, which tests in
//! other binaries cannot add to. Tests here take `SERIAL` for the same reason.
mod common;

use std::{
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Barrier, Mutex},
    time::Duration,
};

use common::{Client, live_children};
use kaava_ipc::{
    ClientMsg, ServerMsg, endpoint,
    launcher::{DEFAULT_READY_TIMEOUT, ensure_supervisor},
};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const LAUNCHERS: usize = 4;
static SERIAL: Mutex<()> = Mutex::new(());

fn stop(state: &Path) -> Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).stdin(Stdio::null()).output().unwrap()
}

/// Never leave an orphaned supervisor behind, even when an assertion fails.
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
}

fn supervisors() -> Vec<u32> {
    live_children().into_iter().filter(|(_, name)| name.eq_ignore_ascii_case("kaava-supervisor.exe")).map(|(pid, _)| pid).collect()
}

#[test]
fn concurrent_launches_end_with_exactly_one_reachable_supervisor() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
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

    // A launcher returns only once the supervisor it started serves or has exited: the losers are
    // already gone.
    assert_eq!(supervisors(), [ep.pid], "only the serving supervisor may be left");
    assert_eq!(endpoint::read_live(state.path()), Some(ep.clone()));
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
        let mut c = Client::connect(ep.port, &ep.token).await;
        c.send(&ClientMsg::List).await;
        c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
        c.close().await;
    });

    let log = std::fs::read_to_string(state.path().join("supervisor.log")).unwrap();
    assert_eq!(log.matches("listening on").count(), 1, "exactly one supervisor may serve: {log}");
    assert!(!log.contains("not serving"), "no supervisor may be left waiting for the lock: {log}");
}

/// A launcher that fails to read a live endpoint once (an antivirus or backup tool holding the
/// file, say) must not cut the running supervisor off: no new supervisor can serve while the
/// running one holds the instance lock, so losing its file would make it unreachable for good.
/// Nor may the supervisor it started linger: once the running one stopped, it would take over as a
/// supervisor nobody asked for.
#[test]
fn a_launcher_that_cannot_read_the_endpoint_file_still_finds_the_running_supervisor() {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_DELETE: u32 = 4;

    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let ep = ensure_supervisor(state.path(), Path::new(EXE), DEFAULT_READY_TIMEOUT).expect("supervisor starts");

    // Reads fail with a sharing violation while this is open; deleting or replacing it would not.
    let blocker = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_DELETE)
        .open(endpoint::endpoint_path(state.path()))
        .unwrap();
    assert_eq!(endpoint::read(state.path()), None, "the file must be unreadable for the test to mean anything");
    let launcher = {
        let state = state.path().to_path_buf();
        std::thread::spawn(move || ensure_supervisor(&state, Path::new(EXE), DEFAULT_READY_TIMEOUT))
    };
    std::thread::sleep(Duration::from_secs(1));
    drop(blocker);

    assert_eq!(launcher.join().unwrap(), Ok(ep.clone()), "the launcher must end up at the running supervisor");
    assert_eq!(supervisors(), [ep.pid], "the supervisor the second launcher started must be gone");
    assert_eq!(endpoint::read_live(state.path()), Some(ep.clone()));
    let out = stop(state.path());
    assert!(out.status.success(), "stop failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains(&format!("(pid {}) stopped", ep.pid)));
    assert!(supervisors().is_empty(), "no supervisor may take over after stop: {:?}", supervisors());
}
