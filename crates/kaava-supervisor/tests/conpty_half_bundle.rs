//! A `conpty.dll` beside the supervisor without its `OpenConsole.exe` (a half-copied install) is
//! not the bundle: `load_conpty` says the sessions get the inbox conhost, and they must, from
//! kernel32's own ConPTY, not from that `conpty.dll` (which would quietly start the inbox conhost
//! itself, while the process reports a module it never meant to load). portable-pty asks for
//! `conpty.dll` by bare name, so the application directory must not be searched. A test binary of
//! its own (a fresh process in which ConPTY has not been loaded), for the reason in `dll_search.rs`.

#[path = "common/decoy.rs"]
mod decoy;

use std::path::PathBuf;

use decoy::{children, loaded_conpty, marker_session};
use kaava_supervisor::dll_search::{ConsoleHost, load_conpty};

/// Removes the copied DLL when the test ends, pass or fail.
struct Remove(PathBuf);
impl Drop for Remove {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn a_conpty_dll_beside_the_exe_without_openconsole_is_never_loaded() {
    let beside = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    assert!(!beside.join("OpenConsole.exe").exists(), "{} has an OpenConsole.exe", beside.display());
    let dll = beside.join("conpty.dll");
    std::fs::copy(PathBuf::from(env!("KAAVA_CONPTY_VENDOR_DIR")).join("conpty.dll"), &dll).unwrap();
    let _remove = Remove(dll.clone());
    assert_eq!(loaded_conpty(), None, "conpty.dll was loaded before any session started");

    let (manager, id) = marker_session();
    let hosts: Vec<_> = children().into_iter().map(|(name, _)| name.to_ascii_lowercase()).collect();
    manager.kill_all();

    let host = load_conpty().unwrap();
    assert!(matches!(host, ConsoleHost::Inbox(why) if why.contains("without OpenConsole.exe")), "{host:?}");
    assert_eq!(loaded_conpty(), None, "session {id} loaded {} although the bundle is incomplete", dll.display());
    assert!(hosts.iter().any(|h| h == "conhost.exe"), "children {hosts:?}");
}
