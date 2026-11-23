//! Test helper (used by `tests/server_e2e.rs`): writes numbered lines to its console, so a client
//! can be overrun and every chunk of the stream is distinct.
//!
//! Usage:
//! - `kaava-test-flood [lines]`: as fast as the console accepts them (default: until killed).
//! - `kaava-test-flood --kibps N`: paced at N KiB/s, until killed.
//! - `kaava-test-flood --burst-kib B --pause-ms P --pulse-kib K --every-ms M`: B KiB as fast as
//!   the console accepts, nothing for P ms, then K KiB every M ms, until killed.
//! - `--query-every N` (after any of these): a DA1 query (`ESC [ c`) after every N-th line, so a
//!   test can count who answers it.
use std::{
    io::Write,
    time::{Duration, Instant},
};

struct Lines<W: Write> {
    out: W,
    next: u64,
    line: String,
    /// A DA1 query after every this many lines (0: none).
    query_every: u64,
}

impl<W: Write> Lines<W> {
    /// Writes one line; returns its length, or `None` once the console is gone.
    fn one(&mut self) -> Option<u64> {
        use std::fmt::Write as _;
        self.line.clear();
        let _ = writeln!(self.line, "kaava-flood {:010} the quick brown fox jumps over the lazy dog", self.next);
        self.next += 1;
        if self.query_every > 0 && self.next.is_multiple_of(self.query_every) {
            self.line.push_str("\x1b[c");
        }
        self.out.write_all(self.line.as_bytes()).ok()?;
        Some(self.line.len() as u64)
    }

    /// Writes lines until at least `bytes` have been written.
    fn at_least(&mut self, bytes: u64) -> Option<()> {
        let mut written = 0;
        while written < bytes {
            written += self.one()?;
        }
        Some(())
    }
}

fn sleep_until(at: Instant) {
    if let Some(d) = at.checked_duration_since(Instant::now()) {
        std::thread::sleep(d);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| -> u64 {
        let at = args.iter().position(|a| a == name).unwrap_or_else(|| panic!("missing {name}"));
        args.get(at + 1).and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("{name} needs a number"))
    };
    let query_every = args.iter().position(|a| a == "--query-every").map_or(0, |_| flag("--query-every"));
    let mut lines = Lines { out: std::io::stdout().lock(), next: 0, line: String::new(), query_every };
    match args.first().map(String::as_str) {
        Some("--kibps") => {
            let rate = (flag("--kibps") * 1024) as f64;
            let start = Instant::now();
            let mut written = 0;
            loop {
                let due = (start.elapsed().as_secs_f64() * rate) as u64;
                while written < due {
                    let Some(n) = lines.one() else { return };
                    written += n;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Some("--burst-kib") => {
            let (burst, pause, pulse, every) = (flag("--burst-kib"), flag("--pause-ms"), flag("--pulse-kib"), flag("--every-ms"));
            if lines.at_least(burst * 1024).is_none() {
                return;
            }
            let start = Instant::now() + Duration::from_millis(pause);
            for k in 0.. {
                sleep_until(start + Duration::from_millis(every * k));
                if lines.at_least(pulse * 1024).is_none() {
                    return;
                }
            }
        }
        limit => {
            let limit = limit.and_then(|s| s.parse::<u64>().ok()).unwrap_or(u64::MAX);
            for _ in 0..limit {
                if lines.one().is_none() {
                    return;
                }
            }
            let _ = lines.out.flush();
        }
    }
}
