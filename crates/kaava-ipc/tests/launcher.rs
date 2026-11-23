use std::{
    fs,
    net::TcpListener,
    path::Path,
    time::{Duration, Instant},
};

use kaava_ipc::{
    Endpoint, endpoint,
    launcher::{DEFAULT_READY_TIMEOUT, LOCK_WAIT, ensure_supervisor},
};

const NO_SUCH_EXE: &str = r"C:\definitely\not\here\kaava-supervisor.exe";
/// Exits immediately (code 0) without ever writing an endpoint file.
const EXITS_AT_ONCE: &str = r"C:\Windows\System32\whoami.exe";

#[test]
fn reuses_live_supervisor_without_spawning() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let pid = std::process::id();
    let ep = Endpoint {
        port: listener.local_addr().unwrap().port(),
        token: "t".into(),
        pid,
        started: endpoint::process_started(pid).unwrap(),
    };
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

/// A launcher never deletes the endpoint file, stale or not: the supervisor it starts replaces a
/// stale one while holding the instance lock (`launcher_starts_a_new_supervisor_when_the_recorded_one_died`
/// in kaava-supervisor). Deleting it here could delete the file of a supervisor that a concurrent
/// launch started a moment ago, or one that merely failed to read once.
#[test]
fn stale_endpoint_file_is_left_for_the_new_supervisor_to_replace() {
    let dir = tempfile::tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // closed immediately
    let stale = Endpoint { port, token: "old".into(), pid: 1, started: 1 };
    endpoint::write(dir.path(), &stale).unwrap();
    let got = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1));
    assert!(got.is_err(), "{got:?}");
    assert_eq!(endpoint::read(dir.path()), Some(stale), "the launcher must not touch the endpoint file");
}

#[test]
fn ready_timeout_outlasts_a_relaunch_during_shutdown() {
    // A relaunch while the previous supervisor shuts down (≤ ~9 s) waits up to LOCK_WAIT in `run`;
    // the launcher must wait longer, so it reports the supervisor's own outcome, not a timeout.
    assert!(DEFAULT_READY_TIMEOUT >= LOCK_WAIT + Duration::from_secs(5), "{DEFAULT_READY_TIMEOUT:?} vs {LOCK_WAIT:?}");
    assert!(LOCK_WAIT >= Duration::from_secs(15), "LOCK_WAIT must cover a ~9 s shutdown: {LOCK_WAIT:?}");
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
