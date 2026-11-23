//! Test helper (used only by `tests/supervisor_process.rs`): delivers CTRL_C_EVENT, then
//! CTRL_BREAK_EVENT, to every process attached to another process's console — what pressing
//! Ctrl+C / Ctrl+Break in that console would do.
//!
//! Usage: `kaava-test-console-ctrl <pid>`
//!
//! The helper joins `<pid>`'s console, so it receives each event too, at the same time as the
//! others. Exits 0 once it has received both; a non-zero code names the step that failed.
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use windows_sys::Win32::System::Console::{
    AttachConsole, CTRL_BREAK_EVENT, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler,
};

static GOT_C: AtomicBool = AtomicBool::new(false);
static GOT_BREAK: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn on_ctrl(kind: u32) -> i32 {
    match kind {
        CTRL_C_EVENT => GOT_C.store(true, Ordering::SeqCst),
        CTRL_BREAK_EVENT => GOT_BREAK.store(true, Ordering::SeqCst),
        _ => return 0,
    }
    1 // handled: the helper itself must survive
}

fn wait_for(flag: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !flag.load(Ordering::SeqCst) {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

fn main() {
    let Some(pid) = std::env::args().nth(1).and_then(|a| a.parse::<u32>().ok()) else {
        eprintln!("usage: kaava-test-console-ctrl <pid>");
        std::process::exit(2);
    };
    // SAFETY: plain console calls; `on_ctrl` is valid for the life of the process.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            std::process::exit(3);
        }
        // Clear an inherited ignore-Ctrl+C flag, or our own handler would never see CTRL_C.
        if SetConsoleCtrlHandler(None, 0) == 0 || SetConsoleCtrlHandler(Some(on_ctrl), 1) == 0 {
            std::process::exit(4);
        }
        if GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) == 0 {
            std::process::exit(5);
        }
        if !wait_for(&GOT_C) {
            std::process::exit(6);
        }
        if GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, 0) == 0 {
            std::process::exit(7);
        }
        if !wait_for(&GOT_BREAK) {
            std::process::exit(8);
        }
    }
}
