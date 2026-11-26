//! A stand-in for the user's own status-line command (tests/shim.rs): it prints its arguments and
//! its whole stdin back, with bytes a re-encoding would change (a CR LF, a lone LF, a non-UTF-8
//! byte, no final newline), writes a line to stderr, and exits with `--exit=<n>` (else 0).

use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = args.iter().find_map(|a| a.strip_prefix("--exit=")).and_then(|n| n.parse::<i32>().ok()).unwrap_or(0);
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).unwrap();
    let mut out = std::io::stdout().lock();
    out.write_all(b"standin\r\n").unwrap();
    out.write_all(args.join("\u{1f}").as_bytes()).unwrap();
    out.write_all(b"\n\xff[").unwrap();
    out.write_all(&input).unwrap();
    out.write_all(b"]").unwrap();
    out.flush().unwrap();
    eprint!("standin stderr");
    std::process::exit(code);
}
