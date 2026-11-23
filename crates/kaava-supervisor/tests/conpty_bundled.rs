//! With the bundle (vendor/conpty, put next to `kaava-supervisor.exe` by build.rs), sessions run
//! under exactly that conpty.dll and its OpenConsole.exe, even with a working conpty.dll earlier on
//! PATH. A test binary of its own, for the reason in `dll_search.rs`; keep it to this one test.

#[path = "common/decoy.rs"]
mod decoy;

use std::path::PathBuf;

use decoy::{children, loaded_conpty, marker_session, put_decoy_on_path, same_dir, sha256};
use kaava_supervisor::dll_search::{ConsoleHost, load_conpty, use_conpty_from};

#[test]
fn sessions_run_under_the_bundled_conpty_and_openconsole_not_the_decoy_on_path() {
    let (_dir, decoy) = put_decoy_on_path();
    let vendor = PathBuf::from(env!("KAAVA_CONPTY_VENDOR_DIR"));
    assert!(use_conpty_from(&vendor), "the ConPTY directory was already chosen");
    assert_eq!(loaded_conpty(), None, "conpty.dll was loaded before any session started");

    let (manager, id) = marker_session();
    let hosts = children();
    manager.kill_all();

    assert_eq!(load_conpty().unwrap(), &ConsoleHost::Bundled(vendor.clone()));
    // Told apart from the decoy by where it came from, and by its bytes.
    let dll = loaded_conpty().expect("no conpty.dll loaded: the session fell back to the inbox ConPTY");
    assert!(dll.parent().is_some_and(|d| same_dir(d, &vendor)), "loaded {} instead of the bundle in {}", dll.display(), vendor.display());
    assert_eq!(sha256(&dll), env!("KAAVA_CONPTY_DLL_SHA256"), "the loaded conpty.dll is not the verified build");
    assert_ne!(sha256(&dll), sha256(&decoy));
    // The session's console host is the bundled OpenConsole, not System32's conhost.
    let open_console: Vec<_> = hosts.iter().filter(|(n, _)| n.eq_ignore_ascii_case("OpenConsole.exe")).collect();
    assert_eq!(open_console.len(), 1, "session {id}: children {hosts:?}");
    assert!(open_console[0].1.parent().is_some_and(|d| same_dir(d, &vendor)), "OpenConsole runs from {}", open_console[0].1.display());
    assert!(!hosts.iter().any(|(n, _)| n.eq_ignore_ascii_case("conhost.exe")), "an inbox conhost runs too: {hosts:?}");
}
