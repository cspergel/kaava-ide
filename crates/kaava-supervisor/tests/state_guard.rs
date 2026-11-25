//! Gate E10, the state half, on the real `kaava-supervisor`: run as a test (`KAAVA_TEST=1`), it
//! refuses the user's own state folder (`%LOCALAPPDATA%\Kaava`) before creating anything there,
//! and works in a scratch folder beside it. `LOCALAPPDATA` points at a temporary folder holding a
//! `Kaava\` of its own, so nothing here can reach the user's real state, even if the guard fails.
use std::{
    io::Read,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

use kaava_ipc::endpoint;

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");

/// The supervisor, as a test runs it, with `LOCALAPPDATA` = `lad` and `KAAVA_STATE_DIR` = `state`
/// (`None`: unset, so the default folder).
fn supervisor(cmd: &str, lad: &Path, state: Option<&Path>) -> Command {
    let mut c = Command::new(EXE);
    c.arg(cmd).env("LOCALAPPDATA", lad).env("KAAVA_TEST", "1").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    match state {
        Some(dir) => c.env("KAAVA_STATE_DIR", dir),
        None => c.env_remove("KAAVA_STATE_DIR"),
    };
    c
}

/// Waits up to `limit` for `child` to exit. If it is still running then (it is serving: the guard
/// let it through), it is stopped (by `stop`, else killed, by this test's own handle) and `None`
/// returned.
fn exited_within(child: &mut Child, limit: Duration, lad: &Path, state: Option<&Path>) -> Option<ExitStatus> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = supervisor("stop", lad, state).output();
    if child.try_wait().unwrap().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    None
}

fn stderr_of(child: &mut Child) -> String {
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    err
}

#[test]
fn a_test_supervisor_refuses_the_default_state_folder_and_creates_nothing_there() {
    let lad = tempfile::tempdir().unwrap();
    let real = lad.path().join("Kaava");
    std::fs::create_dir(&real).unwrap();
    let mut child = supervisor("run", lad.path(), None).spawn().unwrap();
    let status = exited_within(&mut child, Duration::from_secs(10), lad.path(), None);
    let err = stderr_of(&mut child);
    let status = status.unwrap_or_else(|| panic!("a test supervisor served from the default state folder: {err}"));
    assert!(!status.success(), "{status:?} {err}");
    assert!(err.contains("KAAVA_STATE_DIR"), "the refusal names the variable to set: {err}");
    let left: Vec<_> = std::fs::read_dir(&real).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "the refused folder was written to: {left:?}");

    // `stop` too: a test never stops the user's own supervisor.
    let out = supervisor("stop", lad.path(), None).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("KAAVA_STATE_DIR"));
}

#[test]
fn a_scratch_folder_beside_it_works_and_is_closed_cleanly_at_stop() {
    let lad = tempfile::tempdir().unwrap();
    std::fs::create_dir(lad.path().join("Kaava")).unwrap();
    let state = lad.path().join("Kaava-scratch");
    let mut child = supervisor("run", lad.path(), Some(&state)).spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while endpoint::read_live(&state).is_none() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("the supervisor exited ({status:?}): {}", stderr_of(&mut child));
        }
        assert!(Instant::now() < deadline, "no endpoint within 15 s");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(state.join("state.db").exists(), "the state database was not opened");
    let out = supervisor("stop", lad.path(), Some(&state)).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let status = exited_within(&mut child, Duration::from_secs(15), lad.path(), Some(&state)).expect("stopped");
    assert!(status.success(), "{status:?}");
    let c = rusqlite::Connection::open(state.join("state.db")).unwrap();
    let clean: String = c.query_row("SELECT value FROM settings WHERE key = 'clean_shutdown'", [], |r| r.get(0)).unwrap();
    assert_eq!(clean, "1", "a graceful stop closes the state database last, marked clean");
    assert_eq!(std::fs::read_dir(lad.path().join("Kaava")).unwrap().count(), 0, "the real folder's stand-in was written to");
}

#[test]
fn a_state_folder_on_a_network_path_is_refused() {
    let lad = tempfile::tempdir().unwrap();
    // This test's own folder, through the admin share: should the check fail, whatever is
    // created lands in it.
    let local = lad.path().to_string_lossy().into_owned();
    let (drive, rest) = local.split_once(r":\").expect("a drive-letter temp folder");
    let net = std::path::PathBuf::from(format!(r"\\localhost\{}$\{rest}\net", drive.to_lowercase()));
    let net = net.as_path();
    let mut child = supervisor("run", lad.path(), Some(net)).spawn().unwrap();
    let status = exited_within(&mut child, Duration::from_secs(10), lad.path(), Some(net));
    let err = stderr_of(&mut child);
    let status = status.unwrap_or_else(|| panic!("a supervisor served from a network folder: {err}"));
    assert!(!status.success());
    assert!(err.contains("local disk"), "{err}");
}

/// Review fix 8: in an integration test the library is built without `cfg(test)`; the test guard
/// holds all the same, without `KAAVA_TEST`, because cargo runs this harness from `deps`.
#[test]
fn an_integration_test_is_a_test_without_kaava_test() {
    assert!(kaava_supervisor::state::guard::is_test_harness(), "{:?}", std::env::current_exe());
    assert!(kaava_supervisor::state::guard::test_mode());
}
