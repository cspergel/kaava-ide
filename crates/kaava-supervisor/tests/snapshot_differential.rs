//! The differential fuzz at a fixed size (docs/plans/2026-11-23-headless-vt.md, Task 5, G8 and
//! G11; see `common/differential.rs`).
//!
//! - **Committed cases** (`fixtures/vt/differential.json`): the targeted cases below, the seeded
//!   cases 0..[`SEEDS`] and every stream the live run found (`fixtures/vt/differential-found/`),
//!   each with the engine's snapshot and grid. `apps/desktop/src/snapshot.differential.test.ts`
//!   holds them to a reference xterm.js, cell for cell; here each must still be what the engine
//!   writes (rerun with `KAAVA_UPDATE_FIXTURES=1` after a deliberate change), pass
//!   `snapshot::audit`, and round-trip byte for byte (G11).
//! - **The live run** (ignored): `KAAVA_FUZZ_CASES=20000 cargo test --release --test
//!   snapshot_differential -- --ignored --nocapture` runs seeds from `KAAVA_FUZZ_FROM` (default
//!   1 000 000) against `node apps/desktop/scripts/snapshot-differential.mjs serve`, with every
//!   sequence class (`Alphabet::All`). A failing stream is written to `differential-found/`; it
//!   becomes a committed case at the next update (and a pending entry in the TypeScript test when
//!   it is the engine's own model that differs, not the snapshot). `KAAVA_FUZZ_FOUND=<dir>` writes
//!   them elsewhere (a survey that should not become committed cases).
#[path = "common/differential.rs"]
mod differential;

use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

use differential::{Alphabet, Case, digest, engine, fixtures, record, seeded, snapshot};
use kaava_supervisor::engine::{Engine, canonical, snapshot::audit};
use serde_json::{Value, json};

/// Seeded cases committed (a few hundred, small: the TypeScript test runs them in seconds).
const SEEDS: u64 = 300;

/// Targeted cases: the review's, and what the fuzz is weakest at reaching.
fn targeted() -> Vec<Case> {
    let case = |name: &str, cols: u16, rows: u16, stream: &[u8]| Case { name: name.into(), cols, rows, stream: stream.to_vec() };
    vec![
        // I2: a row continuing over an erased last cell.
        case("wide-overwrite-keeps-wrap", 10, 4, "abcdefgh日X\x1b[1;9Hy\x1b[3;1H".as_bytes()),
        case("wide-spacer-wrap-bg", 10, 3, "\x1b[44m12345678日\x1b[0mX\x1b[1;9Hy".as_bytes()),
        case("erased-row-still-wraps", 10, 3, b"0123456789abc\x1b[1;1H\x1b[2K"),
        case("erased-last-cell-with-bg", 10, 3, b"abcdefghij\x1b[44mk\x1b[1;4H\x1b[K\x1b[0m"),
        // The saved cursor at a pending wrap.
        case("saved-cursor-pending-wrap", 10, 3, b"0123456789\x1b7\x1b[H"),
        case("saved-cursor-pending-wrap-erased", 10, 3, b"0123456789\x1b7\x1b[1;10H\x1b[X\x1b[H"),
        // I3: C1 controls in a title, a URI, an id.
        case("title-c1", 10, 3, "line1\r\nline2\x1b]2;ok\u{9c}\u{9b}2J\x07".as_bytes()),
        case("uri-c1-st", 10, 3, "\x1b]8;;http://x/\u{9c}Z\x1b\\abcdefghijklmn\x1b]8;;\x1b\\".as_bytes()),
        case("uri-c1-osc52", 10, 3, "\x1b]8;;http://e/\u{9d}52;c;SGk=\x1b\\ab\x1b]8;;\x1b\\c".as_bytes()),
        case("explicit-alacritty-id", 10, 3, b"\x1b]8;id=x_alacritty;http://e/1\x1b\\ab\x1b]8;;\x1b\\c"),
        // C1: one endless line, cut to xterm.js's scrollback (at 2 columns, the row cap binds).
        case("endless-line-2x2", 2, 2, &b"ab".repeat(15_000)),
        case("endless-line-3x2-red", 3, 2, format!("\x1b[31m{}\x1b[0m", "abc".repeat(12_000)).as_bytes()),
    ]
}

/// Every committed case's stream: targeted, seeded, found.
fn cases() -> Vec<Case> {
    let mut all = targeted();
    all.extend((0..SEEDS).map(|seed| seeded(seed, Alphabet::Settled)));
    let found = fixtures().join("differential-found");
    let mut files: Vec<_> = std::fs::read_dir(&found).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default();
    files.sort();
    for path in files.into_iter().filter(|p| p.extension().is_some_and(|x| x == "bin")) {
        // found-<seed>-<cols>x<rows>.bin
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let size = stem.rsplit('-').next().unwrap();
        let (cols, rows) = size.split_once('x').unwrap_or_else(|| panic!("{stem}: no size"));
        all.push(Case { name: stem.clone(), cols: cols.parse().unwrap(), rows: rows.parse().unwrap(), stream: std::fs::read(&path).unwrap() });
    }
    all
}

#[test]
fn the_committed_cases_are_what_the_engine_writes() {
    let path = fixtures().join("differential.json");
    let now: Vec<Value> = cases().iter().map(record).collect();
    if std::env::var_os("KAAVA_UPDATE_FIXTURES").is_some_and(|v| v == "1") {
        // One case a line: compact, and a change shows as the cases it touches.
        let body: Vec<String> = now.iter().map(|c| serde_json::to_string(c).unwrap()).collect();
        std::fs::write(&path, format!("{{\"cases\": [\n{}\n]}}\n", body.join(",\n"))).unwrap();
        return;
    }
    let committed: Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("fixtures/vt/differential.json")).unwrap();
    let committed = committed["cases"].as_array().unwrap();
    let changed: Vec<&str> = now.iter().zip(committed).filter(|(a, b)| a != b).map(|(a, _)| a["name"].as_str().unwrap()).collect();
    assert!(
        changed.is_empty() && now.len() == committed.len(),
        "{} of {} cases changed ({} committed): {changed:?}; if intended, rerun with KAAVA_UPDATE_FIXTURES=1, then `pnpm test snapshot.differential`",
        changed.len(),
        now.len(),
        committed.len()
    );
}

#[test]
fn every_case_writes_only_allowed_sequences_and_round_trips() {
    for case in cases() {
        let e = engine(&case);
        let first = snapshot(&e);
        audit(&first).unwrap_or_else(|why| panic!("{}: {why}", case.name));
        let back = Engine::restore(case.cols, case.rows, &first);
        let second = snapshot(&back);
        assert!(first == second, "{}: the rebuilt engine's snapshot differs ({} vs {} bytes)", case.name, first.len(), second.len());
    }
}

/// A reference xterm.js, through `snapshot-differential.mjs serve`.
struct Reference {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
}

impl Reference {
    fn start() -> Self {
        let desktop = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop");
        let mut child = Command::new("node")
            .args(["scripts/snapshot-differential.mjs", "serve"])
            .current_dir(desktop)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // xterm.js reports malformed sequences on the console: noise here.
            .stderr(Stdio::null())
            .spawn()
            .expect("node (the reference needs apps/desktop's node_modules: pnpm install)");
        let out = BufReader::new(child.stdout.take().unwrap());
        Self { child, out }
    }

    /// The reference's dump of the stream, and of a fresh terminal given the snapshot; `Err` with
    /// the error when xterm.js throws on the stream (its own bug: nothing to compare).
    fn dumps(&mut self, case: &Case, snap: &[u8]) -> Result<(String, String), String> {
        let req = json!({ "stream": differential::encode64(&case.stream), "snap": differential::encode64(snap), "cols": case.cols, "rows": case.rows });
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{req}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("the reference replied {line:?}: {e}"));
        if let Some(threw) = v["threw"].as_str() {
            return Err(threw.to_string());
        }
        Ok((v["reference"].as_str().unwrap().to_string(), v["drawn"].as_str().unwrap().to_string()))
    }
}

/// The differences between a reference dump and another, bottom-aligned (all lines when `whole`).
fn differences(reference: &str, other: &str, whole: bool) -> Vec<String> {
    let ((ra, rs), (oa, os)) = (digest(reference), digest(other));
    let mut found = Vec::new();
    if whole && ra.len() != oa.len() {
        found.push(format!("{} lines in the reference, {} here", ra.len(), oa.len()));
    }
    let text = |dump: &str, k: usize| dump.lines().filter(|l| l.starts_with("line ")).rev().nth(k - 1).unwrap_or("").to_string();
    for k in 1..=ra.len().min(oa.len()) {
        if ra[ra.len() - k] != oa[oa.len() - k] {
            found.push(format!("line -{k}:\n  reference: {}\n  this:      {}", text(reference, k), text(other, k)));
        }
    }
    for (a, b) in rs.iter().zip(&os) {
        if a != b {
            found.push(format!("state:\n  reference: {a}\n  this:      {b}"));
        }
    }
    found
}

#[test]
#[ignore = "live: needs node and apps/desktop's node_modules; KAAVA_FUZZ_CASES, KAAVA_FUZZ_FROM"]
fn differential_fuzz_against_xterm_js() {
    let count: u64 = std::env::var("KAAVA_FUZZ_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(2_000);
    let from: u64 = std::env::var("KAAVA_FUZZ_FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(1_000_000);
    let alphabet = if std::env::var("KAAVA_FUZZ_ALPHABET").is_ok_and(|v| v == "settled") { Alphabet::Settled } else { Alphabet::All };
    // `KAAVA_FUZZ_FOUND`: somewhere else than the committed `differential-found/` (a survey).
    let found_dir = std::env::var_os("KAAVA_FUZZ_FOUND").map_or_else(|| fixtures().join("differential-found"), std::path::PathBuf::from);
    let mut reference = Reference::start();
    let (mut engine_model, mut snapshot_only, mut threw) = (0, 0, Vec::new());
    for seed in from..from + count {
        let case = seeded(seed, alphabet);
        let e = engine(&case);
        let snap = snapshot(&e);
        let (want, drawn) = match reference.dumps(&case, &snap) {
            Ok(dumps) => dumps,
            Err(e) => {
                threw.push(seed);
                println!("REFERENCE seed {seed} at {}x{}: xterm.js threw: {e}", case.cols, case.rows);
                continue;
            }
        };
        let grid = differences(&want, &canonical::dump(&e), false);
        let via = differences(&want, &drawn, true);
        let bad_audit = audit(&snap).err();
        if grid.is_empty() && via.is_empty() && bad_audit.is_none() {
            continue;
        }
        // The engine's own grid differs: its model (the vendored crates); else the snapshot.
        let kind = if grid.is_empty() { "SNAPSHOT" } else { "ENGINE" };
        if grid.is_empty() {
            snapshot_only += 1;
        } else {
            engine_model += 1;
        }
        std::fs::create_dir_all(&found_dir).unwrap();
        std::fs::write(found_dir.join(format!("found-{seed}-{}x{}.bin", case.cols, case.rows)), &case.stream).unwrap();
        println!("{kind} seed {seed} at {}x{}:", case.cols, case.rows);
        for d in grid.iter().chain(&via).take(4).chain(bad_audit.iter()) {
            println!("  {d}");
        }
    }
    println!("{count} cases: {snapshot_only} differ in the snapshot only, {engine_model} in the engine's own grid; xterm.js threw on {}: {threw:?}", threw.len());
    assert_eq!(snapshot_only, 0, "snapshot differences (written to {found_dir:?})");
}
