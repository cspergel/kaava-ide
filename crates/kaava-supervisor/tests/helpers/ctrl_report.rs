//! Test helper (used only by `tests/pty_session.rs`): prints `ready`, then a line for every
//! console control event it receives (`got CTRL_C_EVENT`, `got CTRL_BREAK_EVENT`), handling each
//! so it keeps running. Exits after 60 s.
use std::{io::Write, time::Duration};

use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};

unsafe extern "system" fn on_ctrl(kind: u32) -> i32 {
    let name = match kind {
        CTRL_C_EVENT => "CTRL_C_EVENT",
        CTRL_BREAK_EVENT => "CTRL_BREAK_EVENT",
        _ => return 0,
    };
    let mut out = std::io::stdout();
    let _ = writeln!(out, "got {name}");
    let _ = out.flush();
    1
}

fn main() {
    // SAFETY: installs a handler that only writes to stdout.
    unsafe {
        SetConsoleCtrlHandler(None, 0);
        SetConsoleCtrlHandler(Some(on_ctrl), 1);
    }
    println!("ready");
    let _ = std::io::stdout().flush();
    std::thread::sleep(Duration::from_secs(60));
}
