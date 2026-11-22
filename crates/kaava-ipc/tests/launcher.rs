use std::{net::TcpListener, path::Path, time::Duration};

use kaava_ipc::{Endpoint, endpoint, launcher::ensure_supervisor};

const NO_SUCH_EXE: &str = r"C:\definitely\not\here\kaava-supervisor.exe";

#[test]
fn reuses_live_supervisor_without_spawning() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = Endpoint { port: listener.local_addr().unwrap().port(), token: "t".into(), pid: 1 };
    endpoint::write(dir.path(), &ep).unwrap();
    // A spawn attempt would fail (bogus exe), so Ok proves no spawn happened.
    let got = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1));
    assert_eq!(got, Ok(ep));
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
    let _ = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1));
    assert!(!endpoint::endpoint_path(dir.path()).exists());
}
