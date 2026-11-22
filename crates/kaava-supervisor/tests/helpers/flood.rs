//! Test helper (used by `tests/server_e2e.rs`): floods its console with numbered lines, as fast as
//! the console accepts them, so a client can be overrun and every chunk of the stream is distinct.
//!
//! Usage: `kaava-test-flood [lines]` (default: until killed).
use std::io::Write;

fn main() {
    let limit = std::env::args().nth(1).and_then(|s| s.parse::<u64>().ok()).unwrap_or(u64::MAX);
    let mut out = std::io::stdout().lock();
    let mut line = String::new();
    for i in 0..limit {
        use std::fmt::Write as _;
        line.clear();
        let _ = writeln!(line, "kaava-flood {i:010} the quick brown fox jumps over the lazy dog");
        if out.write_all(line.as_bytes()).is_err() {
            return;
        }
    }
    let _ = out.flush();
}
