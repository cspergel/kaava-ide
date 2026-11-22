//! Test helper (used only by `tests/pty_session.rs`): a console program that handles
//! CTRL_CLOSE_EVENT, the signal a terminal's ClosePseudoConsole delivers when a tab is closed.
//!
//! Usage: `kaava-test-ctrl-close <graceful|ignore> <marker-file>`
//! - On CTRL_CLOSE_EVENT both modes first create `<marker-file>`.
//! - `graceful` then exits with code 42 (a clean shutdown).
//! - `ignore` then blocks forever, like a program that hangs while cleaning up.
//!
//! Prints `ready` once the handler is installed, then idles.
use std::{io::Write, path::PathBuf, sync::OnceLock, time::Duration};

use windows_sys::Win32::System::Console::{CTRL_CLOSE_EVENT, SetConsoleCtrlHandler};

static MARKER: OnceLock<PathBuf> = OnceLock::new();
static GRACEFUL: OnceLock<bool> = OnceLock::new();

unsafe extern "system" fn on_ctrl(kind: u32) -> i32 {
    if kind != CTRL_CLOSE_EVENT {
        return 0;
    }
    if let Some(path) = MARKER.get() {
        let _ = std::fs::write(path, b"closed");
    }
    if GRACEFUL.get() == Some(&true) {
        std::process::exit(42);
    }
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(mode), Some(marker)) = (args.next(), args.next()) else {
        eprintln!("usage: kaava-test-ctrl-close <graceful|ignore> <marker-file>");
        std::process::exit(2);
    };
    GRACEFUL.set(mode == "graceful").unwrap();
    MARKER.set(PathBuf::from(marker)).unwrap();
    // SAFETY: `on_ctrl` is a valid handler for the life of the process.
    if unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) } == 0 {
        eprintln!("SetConsoleCtrlHandler failed");
        std::process::exit(3);
    }
    let mut out = std::io::stdout();
    let _ = out.write_all(b"ready\r\n").and_then(|()| out.flush());
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}
