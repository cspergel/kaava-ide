//! Sessions must never pick up a `conpty.dll` from PATH (DLL planting; native parity).
//!
//! The supervisor chooses its ConPTY the first time a pseudoconsole is created
//! (`dll_search::load_conpty`), and keeps that choice for the life of the process. So this is a
//! test binary of its own: it must start as a fresh process in which ConPTY has not been chosen
//! yet. Keep it to this one test.
//!
//! This binary has no bundled ConPTY beside it (cargo builds test binaries into directories of
//! their own, and this one does not opt into the vendored copy): it does what a supervisor whose
//! bundle is missing does. `conpty_bundled.rs` is the other half: with the bundle, the bundle wins.

#[path = "common/decoy.rs"]
mod decoy;

use decoy::{children, loaded_conpty, marker_session, put_decoy_on_path};
use kaava_supervisor::dll_search::{ConsoleHost, load_conpty};

#[test]
fn without_a_bundle_sessions_use_the_inbox_conpty_never_one_from_path() {
    let (_dir, decoy) = put_decoy_on_path();
    assert_eq!(loaded_conpty(), None, "conpty.dll was loaded before any session started");

    let (manager, id) = marker_session();
    let hosts: Vec<_> = children().into_iter().map(|(name, _)| name.to_ascii_lowercase()).collect();
    manager.kill_all();

    // The inbox ConPTY in kernel32: no conpty.dll module at all (the decoy, had it been used, would
    // be one), and System32's conhost.exe hosts the session.
    let loaded = loaded_conpty();
    assert_eq!(loaded, None, "a session loaded a conpty.dll; the decoy is {}", decoy.display());
    assert!(matches!(load_conpty().unwrap(), ConsoleHost::Inbox(_)), "{:?}", load_conpty());
    assert!(hosts.iter().any(|h| h == "conhost.exe"), "session {id}'s host is not conhost.exe: children {hosts:?}");
    assert!(!hosts.iter().any(|h| h == "openconsole.exe"), "children {hosts:?}");
}
