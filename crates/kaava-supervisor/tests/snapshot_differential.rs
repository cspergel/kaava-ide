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
#[path = "common/accept.rs"]
mod accept;
#[path = "common/differential.rs"]
mod differential;

use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

use differential::{Alphabet, Case, digest, engine, fixtures, record, seeded, snapshot};
use kaava_supervisor::engine::{
    Engine, canonical,
    snapshot::{Unwritable, audit, unwritable, unwritable_where},
};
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
        // P11, charsets: xterm.js has one G0-G3 and level; DECSC / DECRC save and restore only
        // the mapping in use; its DEC graphics leave `_` alone.
        case("dec-graphics-underscore", 10, 2, b"\x1b(0q_x\x1b(Bq_x"),
        case("decrc-restores-only-the-mapping", 10, 2, b"\x1b(0\x1b7\x1b(Bq\x1b8q\x1b(Bq"),
        case("decrc-mapping-of-g1", 10, 2, b"\x1b)0\x0e\x1b7\x0fq\x1b8q\x0fq\x0eq"),
        case("decrc-on-the-alternate-screen", 10, 2, b"\x1b(0\x1b[?1049h\x1b7\x1b(B\x1b8q\x1b[?1049lq"),
        // P11, REP: only right after a print, the whole cell, as one print run.
        case("rep-after-print", 10, 2, b"ab\x1b[3b"),
        case("rep-after-a-sequence", 10, 2, b"ab\x1b[1m\x1b[3b\x1b[C\x1b[2b"),
        case("rep-combining-mark", 10, 2, "e\u{301}\x1b[2b".as_bytes()),
        case("rep-wide-over-the-wrap", 6, 3, "abcd日\x1b[2b".as_bytes()),
        case("rep-twice", 10, 2, b"a\x1b[2b\x1b[2b"),
        case("rep-at-a-pending-wrap", 4, 3, b"abcd\x1b[2b"),
        // P11: resetting any mouse protocol ends tracking.
        case("mouse-drag-reset-by-1000", 10, 2, b"\x1b[?1002h\x1b[?1000l"),
        case("mouse-clicks-reset-by-1002", 10, 2, b"\x1b[?1000h\x1b[?1002l"),
        // P11: SD's blank lines have the default background; RI's the erase background.
        case("sd-blank-lines-default-bg", 10, 3, b"ab\r\ncd\x1b[44m\x1b[2T\x1b[0m"),
        case("ri-blank-line-erase-bg", 10, 3, b"ab\x1b[H\x1b[44m\x1bM\x1b[0m"),
        // P11: IND and NEL keep the wrap flag of the row they move onto (LF clears it).
        case("ind-keeps-the-wrap", 10, 3, "0123456789abc\x1b[1;1H\x1bDx\x1b[1;1H\u{84}y".as_bytes()),
        case("nel-keeps-the-wrap", 10, 3, b"0123456789abc\x1b[1;1H\x1bEz"),
        case("lf-clears-the-wrap", 10, 3, b"0123456789abc\x1b[1;1H\nz"),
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
        let at = first.iter().zip(&second).position(|(a, b)| a != b).unwrap_or(first.len().min(second.len()));
        let show = |b: &[u8]| String::from_utf8_lossy(&b[at.saturating_sub(40)..(at + 60).min(b.len())]).into_owned();
        assert!(first == second, "{}: the rebuilt engine's snapshot differs ({} vs {} bytes) at byte {at}:\n  {:?}\n  {:?}", case.name, first.len(), second.len(), show(&first), show(&second));
    }
}

/// The committed cases whose snapshot does not draw as the reference (`differential-pending.json`'s
/// `snapshot` part, held to the reference by the TypeScript test) are exactly the ones
/// `snapshot::unwritable` names, each entry's reason starting with the name, except the cold-history
/// ones (`cold: ...`, which it cannot see; pinned by name).
#[test]
fn the_pending_snapshot_cases_are_the_unwritable_ones() {
    let pending: Value = serde_json::from_str(&std::fs::read_to_string(fixtures().join("differential-pending.json")).unwrap()).unwrap();
    let (engine_part, snapshot_part, reference_part) = (&pending["engine"], &pending["snapshot"], &pending["reference"]);
    let mut wrong = Vec::new();
    for case in cases() {
        if engine_part.get(&case.name).is_some() || reference_part.get(&case.name).is_some() {
            continue; // the engine's grid differs, or the reference throws: the snapshot is not compared
        }
        let e = engine(&case);
        let why = unwritable(e.term(), e.cold());
        match (snapshot_part.get(&case.name).and_then(Value::as_str), why.is_empty()) {
            (None, true) => {}
            (Some(reason), true) if reason.starts_with("cold: ") => {}
            // Writable, not written yet (the snapshot's to do; the TypeScript test still fails
            // the entry once the case draws as the reference).
            (Some(reason), _) if reason.starts_with("pending: ") => {}
            (Some(reason), false) if why.iter().any(|w| reason.starts_with(&format!("{w:?}: "))) => {}
            (reason, _) => wrong.push(format!("{}: pending {reason:?}, snapshot::unwritable {why:?}", case.name)),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Seeds of the live run whose snapshot differs where `snapshot::unwritable` cannot name it, each
/// with why: `cold:` in the cold history, which it cannot see (Risk 5); `pending:` a state the
/// snapshot could write and does not yet. `(alphabet settled, seed, why)`. Each must still differ in
/// the snapshot only; one that matches fails. (None left: the cold history's dead links, the last
/// ones, are not revived since the cold text keeps url ids, and `DeadLink` names them.)
const SNAPSHOT_PINNED: &[(bool, u64, &str)] = &[];

/// Seeds of the live run where the engine's own grid differs from the reference: the vendored
/// model's to fix. `(alphabet settled, seed, why)`. Each must still differ there; one that
/// matches fails, and so does an engine difference on a seed not listed.
const ENGINE_PINNED: &[(bool, u64, &str)] = &[
    (false, 1_000_993, ZERO_WIDTH_OVERFLOW),
    (false, 1_001_055, ZERO_WIDTH_OVERFLOW),
    (false, 1_001_118, ZERO_WIDTH_OVERFLOW),
    (false, 1_001_683, ZERO_WIDTH_OVERFLOW),
];

const ZERO_WIDTH_OVERFLOW: &str = "a zero-width char that joins nothing, at a pending wrap: xterm.js's x becomes cols + 1, which the grid cannot hold";

/// What both terminals are fed after the snapshot is drawn (the continuation check): DECRC, SO
/// and SI with a line-drawing char (the saved cursor, the character sets and mapping), SGR 4 (the
/// pen's hidden `extended`), tabs (the tab stops), then a stream of the same alphabet, then DECSED
/// (protected cells). State a dump does not show, but
/// what follows does, makes them differ. Left out until the snapshot can carry what they show
/// (`accept::CONTINUATION_GAPS`).
fn continuation(case: &Case, alphabet: Alphabet) -> Vec<u8> {
    // `KAAVA_FUZZ_THEN`: this instead (hex), for triage.
    if let Ok(then) = std::env::var("KAAVA_FUZZ_THEN") {
        return (0..then.len() / 2).map(|i| u8::from_str_radix(&then[2 * i..2 * i + 2], 16).unwrap()).collect();
    }
    let mut r = differential::Rng::new(case.stream.len() as u64 ^ 0x5eed_c0de);
    let mut then = b"\x1b8qX\x0eq\x0fq\x1b[4mX\x1b[24m\r\n\tq\tq\r\n".to_vec();
    then.extend(differential::stream(&mut r, case.cols, case.rows, 160, alphabet));
    // DECSED: protected cells (DECSCA, P21) stay.
    then.extend_from_slice(b"\x1b[?2J");
    accept::without_gaps(&then)
}

/// The reference's dump of a stream, the one of the snapshot drawn, and both again after the
/// continuation (when asked).
type Dumps = (String, String, Option<(String, String)>);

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
        self.dumps_then(case, snap, None).map(|d| (d.0, d.1))
    }

    /// [`Reference::dumps`], and with `then` both dumps again once both terminals are fed it.
    fn dumps_then(&mut self, case: &Case, snap: &[u8], then: Option<&[u8]>) -> Result<Dumps, String> {
        let mut req = json!({ "stream": differential::encode64(&case.stream), "snap": differential::encode64(snap), "cols": case.cols, "rows": case.rows });
        if let Some(then) = then {
            req["then"] = json!(differential::encode64(then));
        }
        let stdin = self.child.stdin.as_mut().unwrap();
        writeln!(stdin, "{req}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("the reference replied {line:?}: {e}"));
        if let Some(threw) = v["threw"].as_str() {
            return Err(threw.to_string());
        }
        let after = v["referenceThen"].as_str().map(|r| (r.to_string(), v["drawnThen"].as_str().unwrap().to_string()));
        Ok((v["reference"].as_str().unwrap().to_string(), v["drawn"].as_str().unwrap().to_string(), after))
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
    let (mut engine_model, mut snapshot_only, mut continued, mut threw) = (0, 0, 0, Vec::new());
    // Snapshot-only differences that the reasons `snapshot::unwritable` names explain, cell for
    // cell (`common/accept.rs`; Risk 5): cases per reason.
    let mut tally = std::collections::BTreeMap::<Unwritable, usize>::new();
    let mut unwritable_seeds = 0;
    // Differences after the continuation only, where `accept::hidden_state` names why: per reason.
    let mut hidden = std::collections::BTreeMap::<&str, usize>::new();
    let settled = alphabet == Alphabet::Settled;
    let (mut pinned, mut engine_pinned, mut stale) = (Vec::new(), Vec::new(), Vec::new());
    for seed in from..from + count {
        let pin = SNAPSHOT_PINNED.iter().find(|p| p.0 == settled && p.1 == seed);
        let engine_pin = ENGINE_PINNED.iter().find(|p| p.0 == settled && p.1 == seed);
        let case = seeded(seed, alphabet);
        let e = engine(&case);
        let snap = snapshot(&e);
        let then = continuation(&case, alphabet);
        let (want, drawn, after) = match reference.dumps_then(&case, &snap, Some(&then)) {
            Ok(dumps) => dumps,
            Err(e) => {
                threw.push(seed);
                println!("REFERENCE seed {seed} at {}x{}: xterm.js threw: {e}", case.cols, case.rows);
                continue;
            }
        };
        let (want_then, drawn_then) = after.expect("the dumps after the continuation");
        let grid = differences(&want, &canonical::dump(&e), false);
        let bad_audit = audit(&snap).err();
        if let Some((_, _, why)) = engine_pin {
            if grid.is_empty() {
                stale.push(format!("seed {seed}: pinned in ENGINE_PINNED ({why}), the engine's grid no longer differs"));
            } else {
                engine_pinned.push(seed);
            }
            continue;
        }
        let mut found = Vec::new();
        let mut kind = "SNAPSHOT";
        if !grid.is_empty() {
            kind = "ENGINE";
            found = grid;
        } else {
            let reasons = unwritable_where(e.term(), e.cold());
            let verdict = accept::explain(&want, &drawn, &reasons, true);
            if let Some((_, _, why)) = pin {
                if verdict.unexplained.is_empty() {
                    stale.push(format!("seed {seed}: pinned ({why}), it no longer differs where nothing is named"));
                } else {
                    pinned.push(seed);
                }
                continue;
            }
            found.extend(verdict.unexplained);
            if !verdict.idle.is_empty() {
                found.push(format!("snapshot::unwritable names {:?}, yet nothing differs where they predict", verdict.idle));
            }
            if found.is_empty() && !reasons.is_empty() {
                unwritable_seeds += 1;
                let mut named: Vec<Unwritable> = reasons.iter().map(|r| r.0).collect();
                named.dedup();
                named.iter().for_each(|w| *tally.entry(*w).or_default() += 1);
            } else if found.is_empty() {
                // The continuation: what the snapshot did not carry shows in what follows.
                let mut e_then = engine(&case);
                e_then.feed(&then);
                let engine_then = differences(&want_then, &canonical::dump(&e_then), false);
                if !engine_then.is_empty() {
                    kind = "ENGINE-THEN";
                    found = engine_then;
                } else {
                    found = accept::explain(&want_then, &drawn_then, &accept::continuation_spots(&e), true).unexplained;
                    if let Some(why) = accept::hidden_state(&e, false).filter(|_| !found.is_empty()) {
                        *hidden.entry(why).or_default() += 1;
                        found.clear();
                    }
                    if !found.is_empty() {
                        kind = "CONTINUATION";
                    }
                }
            }
        }
        found.extend(bad_audit);
        if found.is_empty() {
            continue;
        }
        match kind {
            "ENGINE" | "ENGINE-THEN" => engine_model += 1,
            "CONTINUATION" => continued += 1,
            _ => snapshot_only += 1,
        }
        std::fs::create_dir_all(&found_dir).unwrap();
        std::fs::write(found_dir.join(format!("found-{seed}-{}x{}.bin", case.cols, case.rows)), &case.stream).unwrap();
        println!("{kind} seed {seed} at {}x{}:", case.cols, case.rows);
        for d in found.iter().take(4) {
            println!("  {d}");
        }
    }
    println!(
        "{count} cases: {snapshot_only} differ in the snapshot only where nothing is named, {continued} after the continuation only where nothing is named (and where `accept::hidden_state` names why: {hidden:?}), {unwritable_seeds} in the snapshot where it cannot be written, each difference where a reason predicts it (Risk 5; cases per reason: {tally:?}), {} pinned in the snapshot (SNAPSHOT_PINNED): {pinned:?}, {} pinned in the engine's grid (ENGINE_PINNED): {engine_pinned:?}, {engine_model} more in the engine's own grid (after the continuation too); xterm.js threw on {}: {threw:?}",
        pinned.len(),
        engine_pinned.len(),
        threw.len()
    );
    assert!(stale.is_empty(), "{}", stale.join("\n"));
    assert_eq!((snapshot_only, continued, engine_model), (0, 0, 0), "differences (written to {found_dir:?}): snapshot only, after the continuation, engine");
}

/// A stream cut into operations: an escape sequence, a control, or one character.
fn operations(stream: &[u8]) -> Vec<std::ops::Range<usize>> {
    let mut ops = Vec::new();
    let mut i = 0;
    while i < stream.len() {
        let start = i;
        let b = stream[i];
        i += 1;
        if b == 0x1b && i < stream.len() {
            let k = stream[i];
            i += 1;
            match k {
                b'[' => {
                    while i < stream.len() && !(0x40..=0x7e).contains(&stream[i]) {
                        i += 1;
                    }
                    i = (i + 1).min(stream.len());
                }
                b']' | b'P' | b'_' | b'^' | b'X' => {
                    while i < stream.len() && stream[i] != 0x07 && !(stream[i] == 0x1b && stream.get(i + 1) == Some(&b'\\')) {
                        i += 1;
                    }
                    i = (i + if stream.get(i) == Some(&0x1b) { 2 } else { 1 }).min(stream.len());
                }
                0x20..=0x2f => i = (i + 1).min(stream.len()),
                _ => {}
            }
        } else if b >= 0x80 {
            while i < stream.len() && (stream[i] & 0xc0) == 0x80 {
                i += 1;
            }
        }
        ops.push(start..i);
    }
    ops
}

/// The family of an operation: its sequence with the parameters left out (modes and SGR keep
/// theirs: each is a behaviour of its own).
fn family(op: &[u8]) -> String {
    let s = String::from_utf8_lossy(op);
    if let Some(rest) = s.strip_prefix("\x1b[") {
        let private: String = rest.chars().take_while(|c| "?>!=<".contains(*c)).collect();
        let params: String = rest.chars().filter(|c| c.is_ascii_digit() || *c == ';' || *c == ':').collect();
        let fin = rest.chars().last().unwrap_or('?');
        let inter: String = rest.chars().filter(|c| (' '..='/').contains(c)).collect();
        if fin == 'h' || fin == 'l' || fin == 'm' { format!("CSI {private}{params}{inter}{fin}") } else { format!("CSI {private}{inter}{fin}") }
    } else if let Some(rest) = s.strip_prefix("\x1b]") {
        format!("OSC {}", rest.split(';').next().unwrap_or(""))
    } else if let Some(rest) = s.strip_prefix('\x1b') {
        format!("ESC {}", rest.escape_debug())
    } else {
        let c = s.chars().next().unwrap_or('?');
        if c.is_control() {
            format!("C {c:?}")
        } else if c.is_ascii() {
            "ascii".into()
        } else {
            let w = kaava_supervisor::engine::width::char_width(c);
            format!("char w{} U+{:04X}", w.map_or("?".into(), |w| w.to_string()), c as u32)
        }
    }
}

/// What differs between two dumps, as tags: `cell-<field>`, `<cursor|saved>-pen-<field>`,
/// `mode <ref>/<engine>`, `state-<what>`, `isWrapped`, `lines-more`.
fn tags(reference: &str, other: &str) -> Vec<String> {
    type Parsed = (Vec<(char, Vec<String>)>, std::collections::BTreeMap<String, String>);
    const FIELDS: [&str; 8] = ["chars", "width", "written", "fg", "bg", "flags", "ulc", "link"];
    fn parse(dump: &str) -> Parsed {
        let (mut lines, mut state) = (Vec::new(), std::collections::BTreeMap::new());
        for l in dump.lines() {
            if let Some(rest) = l.strip_prefix("line ") {
                let mut cells = Vec::new();
                for tok in rest[2..].split(' ') {
                    match tok.rsplit_once('*').and_then(|(cell, n)| Some((cell, n.parse::<usize>().ok()?))) {
                        Some((cell, n)) => cells.extend(std::iter::repeat_n(cell.to_string(), n)),
                        None => cells.push(tok.to_string()),
                    }
                }
                lines.push((rest.chars().next().unwrap(), cells));
            } else if let Some((k, v)) = l.split_once(' ') {
                state.insert(k.to_string(), v.to_string());
            }
        }
        (lines, state)
    }
    let ((ra, rs), (oa, os)) = (parse(reference), parse(other));
    let mut out = std::collections::BTreeSet::new();
    if oa.len() > ra.len() {
        out.insert("lines-more".to_string());
    }
    for k in 1..=ra.len().min(oa.len()) {
        let (a, b) = (&ra[ra.len() - k], &oa[oa.len() - k]);
        if a.0 != b.0 {
            out.insert("isWrapped".into());
        }
        for (x, y) in a.1.iter().zip(&b.1) {
            for (i, (p, q)) in x.split('|').zip(y.split('|')).enumerate() {
                if p != q {
                    let extra = match (i, p, q) {
                        (7, "?", _) => ":dropped",
                        (7, "", _) => ":extra",
                        (7, _, "") => ":missing",
                        (7, _, _) => ":other",
                        _ => "",
                    };
                    out.insert(format!("cell-{}{extra}", FIELDS[i]));
                }
            }
        }
    }
    for (k, v) in &rs {
        let w = os.get(k).map(String::as_str).unwrap_or("");
        if v == w {
            continue;
        }
        if k == "cursor" || k == "saved" {
            let (p, q): (Vec<&str>, Vec<&str>) = (v.split(' ').collect(), w.split(' ').collect());
            if p.get(..2) != q.get(..2) {
                out.insert(format!("{k}-pos"));
            }
            if let (Some(x), Some(y)) = (p.get(2), q.get(2)) {
                for (i, (a, b)) in x.split('|').zip(y.split('|')).enumerate() {
                    if a != b {
                        out.insert(format!("{k}-pen-{}{}", ["fg", "bg", "flags", "ulc", "link"][i], if a == "?" { ":dropped" } else { "" }));
                    }
                }
            }
        } else if k == "modes" {
            for (a, b) in v.split(' ').zip(w.split(' ')) {
                if a != b {
                    out.insert(format!("mode {a}/{b}"));
                }
            }
        } else {
            out.insert(format!("state-{k}"));
        }
    }
    out.into_iter().collect()
}

/// A triage tool (ignored): for every stream in `KAAVA_TRIAGE_DIR` (`found-<seed>-<C>x<R>.bin`, as
/// the live run writes them), the operation that makes the engine's grid differ from the
/// reference's: a binary search over prefixes cut at operation boundaries that keeps "the prefix
/// before it is equal, this one differs", so it ends on an operation that introduces a difference.
/// One tab-separated line per stream: name, size, op index, family, tags, the operation, the ten
/// operations before it.
#[test]
#[ignore = "tool: KAAVA_TRIAGE_DIR=<dir of found streams>"]
fn triage_found_streams() {
    let dir = std::path::PathBuf::from(std::env::var_os("KAAVA_TRIAGE_DIR").expect("KAAVA_TRIAGE_DIR"));
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "bin")).collect();
    files.sort();
    let mut reference = Reference::start();
    for path in files {
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        let size = stem.rsplit('-').next().unwrap().to_string();
        let (cols, rows) = size.split_once('x').unwrap();
        let (cols, rows): (u16, u16) = (cols.parse().unwrap(), rows.parse().unwrap());
        let stream = std::fs::read(&path).unwrap();
        let ops = operations(&stream);
        let mut differs = |n: usize| -> Result<Vec<String>, String> {
            let end = if n == 0 { 0 } else { ops[n - 1].end };
            let case = Case { name: stem.clone(), cols, rows, stream: stream[..end].to_vec() };
            let (want, _) = reference.dumps(&case, b"")?;
            Ok(tags(&want, &canonical::dump(&engine(&case))))
        };
        match differs(ops.len()) {
            Err(e) => {
                println!("{stem}\t{size}\t-\tTHREW\t{e}\t\t");
                continue;
            }
            Ok(t) if t.is_empty() => {
                println!("{stem}\t{size}\t-\tEQUAL\t\t\t");
                continue;
            }
            Ok(_) => {}
        }
        let (mut lo, mut hi) = (0, ops.len());
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            // A prefix on which xterm.js throws counts as differing.
            if differs(mid).map_or(true, |t| !t.is_empty()) { hi = mid } else { lo = mid }
        }
        let t = differs(hi).unwrap_or_else(|e| vec![format!("threw: {e}")]);
        let op = &stream[ops[hi - 1].clone()];
        let before = &stream[ops[hi.saturating_sub(11)].start..ops[hi - 1].start];
        println!("{stem}\t{size}\t{hi}\t{}\t{}\t{:?}\t{:?}", family(op), t.join(","), String::from_utf8_lossy(op), String::from_utf8_lossy(before));
    }
}

/// One token of the panic fuzz: anything a PTY may carry, malformed sequences and huge
/// parameters included (after the adversarial review's harness).
fn wild_token(r: &mut differential::Rng, out: &mut Vec<u8>) {
    let num = |r: &mut differential::Rng| -> String {
        match r.below(6) {
            0 => String::new(),
            1 => "0".into(),
            2 => format!("{}", r.below(10)),
            3 => format!("{}", r.below(400)),
            4 => format!("{}", r.below(70_000)),
            _ => format!("{}", r.below(4_000_000_000)),
        }
    };
    match r.below(20) {
        0..=3 => out.push(r.below(256) as u8),
        4 => out.extend_from_slice(char::from_u32(r.below(0x11_0000) as u32).unwrap_or('x').encode_utf8(&mut [0; 4]).as_bytes()),
        5 => {
            const TEXT: &[&str] = &["日", "🚀", "\u{301}", "\u{200d}", "\u{fe0f}", "\u{9c}", "\u{9b}", "\u{9d}", "\u{90}", "\u{85}", "\u{84}", "\u{88}", "\u{feff}", "─", "é", "\t", "\r", "\n", "\x08", "\x0e", "\x0f"];
            out.extend_from_slice(TEXT[r.below(TEXT.len() as u64) as usize].as_bytes());
        }
        6..=9 => {
            let prefix = ["", "?", ">", "<", "=", "!"][r.below(6) as usize];
            let params: Vec<String> = (0..r.below(4)).map(|_| num(r)).collect();
            let sep = if r.below(5) == 0 { ":" } else { ";" };
            let inter = ["", "", "", " ", "$", "\"", "'", "!", "#"][r.below(9) as usize];
            let fin = b"@ABCDEFGHIJKLMPSTXZ`abcdefghlmnpqrstuxz{|}~"[r.below(43) as usize] as char;
            out.extend_from_slice(format!("\x1b[{prefix}{}{inter}{fin}", params.join(sep)).as_bytes());
        }
        10 => {
            const MODES: &[u32] = &[1, 3, 5, 6, 7, 9, 12, 25, 45, 47, 66, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1015, 1016, 1042, 1047, 1048, 1049, 2004, 2026, 9001];
            out.extend_from_slice(format!("\x1b[?{}{}", MODES[r.below(MODES.len() as u64) as usize], if r.below(2) == 0 { "h" } else { "l" }).as_bytes());
        }
        11 => {
            let kind = ["0", "1", "2", "4", "8", "10", "52", "133", "7", "9", "1337", ""][r.below(12) as usize];
            let body: String = (0..r.below(40)).map(|_| char::from_u32(r.below(0x3000) as u32).unwrap_or('?')).collect();
            let body = if kind == "8" { format!("{};http://e/{body}", if r.below(2) == 0 { format!("id={}", r.below(3)) } else { String::new() }) } else { body };
            let end = ["\x07", "\x1b\\", "\u{9c}", "", "\x18"][r.below(5) as usize];
            out.extend_from_slice(format!("\x1b]{kind};{body}{end}").as_bytes());
        }
        12 => {
            const ESC: &[&str] = &["\x1b7", "\x1b8", "\x1bc", "\x1bD", "\x1bE", "\x1bM", "\x1bH", "\x1b=", "\x1b>", "\x1b(0", "\x1b(B", "\x1b)0", "\x1b*0", "\x1b+0", "\x1bn", "\x1bo", "\x1bN", "\x1bO", "\x1b#8", "\x1b(A", "\x1bP1$qm\x1b\\", "\x1b_apc\x1b\\", "\x1b^pm\x1b\\", "\x1bX", "\x1b"];
            out.extend_from_slice(ESC[r.below(ESC.len() as u64) as usize].as_bytes());
        }
        13 => out.extend_from_slice(b"line of text\r\n"),
        14 => out.extend(std::iter::repeat_n(b'x', r.below(300) as usize)),
        15 => {
            const SGR: &[&str] = &["0", "1", "4", "4:3", "5", "7", "21", "53", "38;5;200", "48;2;1;2;3", "58;2;9;9;9", "59", "38:2::1:2:3", "48;5", "38;2", "99999"];
            out.extend_from_slice(format!("\x1b[{}m", SGR[r.below(SGR.len() as u64) as usize]).as_bytes());
        }
        16 => out.extend_from_slice(["\x1b[3J", "\x1b[03J", "\x1b[3;1J", "\u{9b}3J"][r.below(4) as usize].as_bytes()),
        _ => out.extend_from_slice(format!("\x1b[{};{}H", r.below(80), r.below(300)).as_bytes()),
    }
}

/// What one case of the panic fuzz did: bytes fed, snapshots taken, the first audit failure, and
/// where the round trip failed (`None`: it held, or `snapshot::unwritable` names why): the first
/// field of the canonical dump that differs between the engine and one rebuilt from its snapshot
/// (`bytes`: only the snapshots differ).
fn wild_case(seed: u64) -> (u64, u64, Option<String>, Option<String>) {
    use alacritty_terminal::grid::Dimensions;
    let mut r = differential::Rng::new(seed);
    let mut e = Engine::new(r.below(260) as u16, r.below(70) as u16);
    let (mut fed, mut snaps, mut bad) = (0, 0, None);
    let check = |e: &Engine, snaps: &mut u64, bad: &mut Option<String>| {
        let s = snapshot(e);
        *snaps += 1;
        if let Err(why) = audit(&s) {
            bad.get_or_insert(why);
        }
        let _ = unwritable(e.term(), e.cold());
        s
    };
    for _ in 0..r.below(12) + 1 {
        let mut buf = Vec::new();
        for _ in 0..r.below(600) + 1 {
            wild_token(&mut r, &mut buf);
        }
        for chunk in buf.chunks(r.below(700) as usize + 1) {
            e.feed(chunk);
        }
        fed += buf.len() as u64;
        if r.below(3) == 0 {
            e.resize(r.below(260) as u16, r.below(70) as u16);
        }
        if r.below(3) == 0 {
            check(&e, &mut snaps, &mut bad);
        }
    }
    let s = check(&e, &mut snaps, &mut bad);
    let back = Engine::restore(e.term().columns() as u16, e.term().screen_lines() as u16, &s);
    let again = snapshot(&back);
    if std::env::var_os("KAAVA_FUZZ_CASE").is_some() && again != s {
        let at = s.iter().zip(&again).position(|(a, b)| a != b).unwrap_or(s.len().min(again.len()));
        let show = |b: &[u8]| String::from_utf8_lossy(&b[at.saturating_sub(60)..(at + 60).min(b.len())]).into_owned();
        println!("the round trip differs at byte {at} of {} / {}:\n  {:?}\n  {:?}", s.len(), again.len(), show(&s), show(&again));
    }
    let round_trip = (again != s && unwritable(e.term(), e.cold()).is_empty()).then(|| first_difference(&canonical::dump(&e), &canonical::dump(&back)));
    (fed, snaps, bad, round_trip)
}

/// The first differing field of two canonical dumps, as a bucket: `line:<field>` for a cell
/// (`chars`, `width`, `written`, `fg`, `bg`, `flags`, `ulc`, `link`), `line:wrapped`, `lines` for
/// their count, else the state line's name (`cursor`, `saved`, `modes`, ...); `bytes` if equal.
fn first_difference(a: &str, b: &str) -> String {
    const FIELDS: [&str; 8] = ["chars", "width", "written", "fg", "bg", "flags", "ulc", "link"];
    let cells = |l: &str| -> Vec<String> {
        l[7..]
            .split(' ')
            .flat_map(|tok| match tok.rsplit_once('*').and_then(|(c, n)| Some((c, n.parse::<usize>().ok()?))) {
                Some((c, n)) => vec![c.to_string(); n],
                None => vec![tok.to_string()],
            })
            .collect()
    };
    let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().filter(|l| l.starts_with("line ")).collect(), b.lines().filter(|l| l.starts_with("line ")).collect());
    for k in 1..=la.len().min(lb.len()) {
        let (x, y) = (la[la.len() - k], lb[lb.len() - k]);
        if x == y {
            continue;
        }
        if x.as_bytes()[5] != y.as_bytes()[5] {
            return "line:wrapped".into();
        }
        for (p, q) in cells(x).iter().zip(&cells(y)) {
            if let Some(i) = p.split('|').zip(q.split('|')).position(|(u, v)| u != v) {
                return format!("line:{}", FIELDS[i]);
            }
        }
        return "line:?".into();
    }
    if la.len() != lb.len() {
        return "lines".into();
    }
    let (sa, sb): (Vec<&str>, Vec<&str>) = (a.lines().filter(|l| !l.starts_with("line ")).collect(), b.lines().filter(|l| !l.starts_with("line ")).collect());
    sa.iter().zip(&sb).find(|(x, y)| x != y).map_or("bytes".into(), |(x, _)| x.split(' ').next().unwrap_or("?").to_string())
}

/// The panic fuzz (C1 of the adversarial review): random bytes, resizes and snapshots for
/// `KAAVA_FUZZ_SECS` (default 60) on every core. No snapshot may panic or fail `snapshot::audit`.
/// `KAAVA_FUZZ_CASE=<hex seed>` runs one case, its panic shown.
#[test]
#[ignore = "fuzz: run in release with --ignored --nocapture; KAAVA_FUZZ_SECS"]
fn snapshots_of_random_streams_and_resizes_never_panic() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    if let Some(seed) = std::env::var("KAAVA_FUZZ_CASE").ok().and_then(|v| u64::from_str_radix(v.trim_start_matches("0x"), 16).ok()) {
        println!("{:?}", wild_case(seed));
        return;
    }
    let secs: u64 = std::env::var("KAAVA_FUZZ_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    let (cases, bytes, snaps) = (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let failures = std::sync::Mutex::new(Vec::new());
    // Round trips that fail where nothing is named, by the first field that differs: (count, a seed).
    let round_trips = std::sync::Mutex::new(std::collections::BTreeMap::<String, (u64, u64)>::new());
    std::panic::set_hook(Box::new(|_| {}));
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) as u64;
    std::thread::scope(|s| {
        for t in 0..threads {
            let (cases, bytes, snaps, round_trips, failures) = (&cases, &bytes, &snaps, &round_trips, &failures);
            s.spawn(move || {
                let mut seed = t << 48;
                while std::time::Instant::now() < end {
                    seed += 1;
                    match std::panic::catch_unwind(|| wild_case(seed)) {
                        Ok((fed, n, bad, round_trip)) => {
                            cases.fetch_add(1, Relaxed);
                            bytes.fetch_add(fed, Relaxed);
                            snaps.fetch_add(n, Relaxed);
                            if let Some(field) = round_trip {
                                round_trips.lock().unwrap().entry(field).or_insert((0, seed)).0 += 1;
                            }
                            if let Some(why) = bad {
                                failures.lock().unwrap().push(format!("AUDIT case {seed:#x}: {why}"));
                            }
                        }
                        Err(p) => {
                            let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                            failures.lock().unwrap().push(format!("PANIC case {seed:#x}: {msg}"));
                        }
                    }
                }
            });
        }
    });
    let _ = std::panic::take_hook();
    let failures = failures.into_inner().unwrap();
    let round_trips = round_trips.into_inner().unwrap();
    println!(
        "{} cases, {:.1} MiB fed, {} snapshots in {secs} s on {threads} threads: {} panics or audit failures; round trips differing where nothing is named: {} ({:?}, as field: (cases, a seed))",
        cases.load(Relaxed),
        bytes.load(Relaxed) as f64 / 1048576.0,
        snaps.load(Relaxed),
        failures.len(),
        round_trips.values().map(|v| v.0).sum::<u64>(),
        round_trips.iter().map(|(k, v)| format!("{k}: ({}, {:#x})", v.0, v.1)).collect::<Vec<_>>()
    );
    assert!(failures.is_empty(), "{}", failures.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
}
