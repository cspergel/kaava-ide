//! `kaava-test-fake-bridge`: a stand-in for `kaava-bridge.exe` in the supervisor's own tests of
//! its lifecycle (`tests/bridge_host.rs`; the phone companion plan, Task 5). Takes the bridge's
//! argv (`--state <dir>`), appends `start <pid> <argv>` to `<dir>/fake-bridge.log`, then, per
//! `<dir>/fake-bridge.mode`: `exit <code>` exits at once with that code (a crash); otherwise it
//! waits for its stdin to close, as the real bridge does, and exits 0.
use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let state = match args.as_slice() {
        [flag, dir] if flag == "--state" => std::path::PathBuf::from(dir),
        _ => std::process::exit(64),
    };
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(state.join("fake-bridge.log")).unwrap();
    writeln!(log, "start {} {:?}", std::process::id(), args).unwrap();
    drop(log);
    let mode = std::fs::read_to_string(state.join("fake-bridge.mode")).unwrap_or_default();
    if let Some(code) = mode.trim().strip_prefix("exit ") {
        std::process::exit(code.parse().unwrap_or(1));
    }
    let mut buf = [0u8; 64];
    while matches!(std::io::stdin().read(&mut buf), Ok(n) if n > 0) {}
}
