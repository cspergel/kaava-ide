use std::{
    fs,
    net::TcpListener,
    path::Path,
    time::{Duration, Instant},
};

use kaava_ipc::{Endpoint, endpoint, launcher::ensure_supervisor};

const NO_SUCH_EXE: &str = r"C:\definitely\not\here\kaava-supervisor.exe";
/// Exits immediately (code 0) without ever writing an endpoint file.
const EXITS_AT_ONCE: &str = r"C:\Windows\System32\whoami.exe";

#[test]
fn reuses_live_supervisor_without_spawning() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = Endpoint { port: listener.local_addr().unwrap().port(), token: "t".into(), pid: std::process::id() };
    endpoint::write(dir.path(), &ep).unwrap();
    // A spawn attempt would fail (bogus exe), so Ok proves no spawn happened.
    let got = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1));
    assert_eq!(got, Ok(ep));
    assert!(endpoint::endpoint_path(dir.path()).exists(), "a live endpoint file must be left alone");
}

#[test]
fn missing_executable_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let err = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1)).unwrap_err();
    assert!(err.contains("failed to start supervisor"), "{err}");
}

#[test]
fn stale_endpoint_file_is_removed_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // closed immediately
    endpoint::write(dir.path(), &Endpoint { port, token: "old".into(), pid: 1 }).unwrap();
    let got = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1));
    assert!(got.is_err(), "{got:?}");
    assert!(!endpoint::endpoint_path(dir.path()).exists());
}

#[test]
fn child_that_exits_before_ready_fails_fast_and_points_at_the_log() {
    let dir = tempfile::tempdir().unwrap();
    let start = Instant::now();
    let err = ensure_supervisor(dir.path(), Path::new(EXITS_AT_ONCE), Duration::from_secs(10)).unwrap_err();
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}; should not wait out the timeout");
    let log = dir.path().join("supervisor.log");
    assert!(err.contains("exited") && err.contains("code 0"), "{err}");
    assert!(err.contains(&log.display().to_string()), "{err}");
    assert!(log.exists());
}

#[test]
fn relaunch_appends_to_the_log_instead_of_truncating_it() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("supervisor.log");
    fs::write(&log, "previous crash\n").unwrap();
    let _ = ensure_supervisor(dir.path(), Path::new(EXITS_AT_ONCE), Duration::from_secs(10));
    assert!(fs::read_to_string(&log).unwrap().starts_with("previous crash\n"));
}
