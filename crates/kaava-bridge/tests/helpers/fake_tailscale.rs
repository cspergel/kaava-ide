//! A stand-in `tailscale` for the bridge's tests: no test ever runs the real one. Named to the
//! bridge with `KAAVA_TEST=1` and `KAAVA_TAILSCALE`.
//!
//! It reads what to do from the folder `KAAVA_FAKE_TS` names, and records every argv it was run
//! with, one line each, in `calls.log` there, before anything else (so a command the bridge must
//! never run is seen even if it fails):
//! - `status --json`: prints `status.json`, or exits with `status.exit`'s code if that file exists;
//! - `serve status --json`: prints `serve.json`, or exits with `serve.exit`'s code;
//! - `sleep_ms`, if present: waits that long first (a command that hangs);
//! - anything else: exits 9, printing nothing.

use std::{fs, io::Write, path::PathBuf, time::Duration};

fn main() {
    let dir = PathBuf::from(std::env::var_os("KAAVA_FAKE_TS").expect("KAAVA_FAKE_TS"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut log = fs::OpenOptions::new().create(true).append(true).open(dir.join("calls.log")).unwrap();
    writeln!(log, "{}", args.join(" ")).unwrap();
    drop(log);
    if let Ok(ms) = fs::read_to_string(dir.join("sleep_ms")) {
        std::thread::sleep(Duration::from_millis(ms.trim().parse().unwrap()));
    }
    let which = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status", "--json"] => "status",
        ["serve", "status", "--json"] => "serve",
        _ => std::process::exit(9),
    };
    if let Ok(code) = fs::read_to_string(dir.join(format!("{which}.exit"))) {
        std::process::exit(code.trim().parse().unwrap());
    }
    let out = fs::read(dir.join(format!("{which}.json"))).unwrap_or_default();
    std::io::stdout().write_all(&out).unwrap();
}
