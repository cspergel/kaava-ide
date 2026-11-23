//! A test tool: feeds a recorded stream to the session engine and prints its state as canonical
//! text (`engine::canonical`, the format `apps/desktop/scripts/xterm-dump.mjs` prints for a
//! reference xterm.js), optionally writing the engine's snapshot too.
//!
//! ```text
//! kaava-engine-dump <stream.bin> <cols> <rows> [--snap <out.snap>]
//! ```
use kaava_supervisor::engine::{Engine, canonical};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = "usage: kaava-engine-dump <stream.bin> <cols> <rows> [--snap <out.snap>]";
    let (Some(file), Some(cols), Some(rows)) = (args.first(), args.get(1), args.get(2)) else {
        eprintln!("{usage}");
        std::process::exit(2);
    };
    let (cols, rows) = match (cols.parse(), rows.parse()) {
        (Ok(c), Ok(r)) => (c, r),
        _ => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    };
    let stream = std::fs::read(file).unwrap_or_else(|e| panic!("cannot read {file}: {e}"));
    let mut engine = Engine::new(cols, rows);
    for chunk in stream.chunks(4096) {
        engine.feed(chunk);
    }
    if let Some(at) = args.iter().position(|a| a == "--snap") {
        let out = args.get(at + 1).unwrap_or_else(|| panic!("{usage}"));
        let mut snap = Vec::new();
        engine.snapshot(&mut snap);
        std::fs::write(out, snap).unwrap_or_else(|e| panic!("cannot write {out}: {e}"));
    }
    print!("{}", canonical::dump(&engine));
}
