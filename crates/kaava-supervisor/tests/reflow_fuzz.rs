//! G9's random half (docs/plans/2026-11-23-headless-vt.md, Task 6): seeded random streams with
//! resizes between them, each run in the engine and in a live reference xterm.js
//! (`node apps/desktop/scripts/reflow-scenarios.mjs serve`), compared after every step, and the
//! engine's final snapshot drawn into a fresh xterm.js and compared with the reference's whole
//! buffer. A failing seed is written to `fixtures/reflow/found-<seed>.json` with the reference's
//! expectations, which makes it a regression scenario of `tests/reflow_fixtures.rs`.
//!
//! Ignored (it needs node and the app's node_modules). Run, from the repository root:
//!
//! ```text
//! cargo test -p kaava-supervisor --release --test reflow_fuzz -- --ignored --nocapture
//! ```
//!
//! `KAAVA_FUZZ_SEEDS` (default 2000) and `KAAVA_FUZZ_FIRST` (default 1) choose the seeds;
//! `KAAVA_FUZZ_RESIZES=0` runs the same streams at a fixed size (a parser differential);
//! `KAAVA_FUZZ_NO_SNAPSHOT=1` skips the snapshot comparison.
#[path = "common/accept.rs"]
mod accept;
#[path = "common/reflow.rs"]
mod reflow;

use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use kaava_supervisor::engine::{
    Engine,
    snapshot::{Unwritable, unwritable_where},
};
use reflow::{Expect, Scenario, Step, apply, compare, decode64, encode64};
use serde_json::{Value, json};

/// xorshift64*, seeded through splitmix64.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Self((z ^ (z >> 31)) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.below(hi - lo + 1)
    }

    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len() as u64) as usize]
    }
}

const WORDS: &[&str] = &["ls", "cargo", "test", "Hello,", "world", "x", "--flag", "C:\\Users", "✓", "│", "─", "…", "●", "PS>", "0123456789", "~/src", "$", "#", "a=b"];
const CJK: &[&str] = &["日", "本", "語", "漢", "字", "テ", "ス", "ト", "か", "な", "한", "글"];
const EMOJI: &[&str] = &["🚀", "✨", "👍", "🤖", "👀", "❤\u{fe0f}", "⚠\u{fe0f}", "🫠"];
const MARKED: &[&str] = &["e\u{301}", "a\u{308}\u{323}", "日\u{301}", "n\u{303}", "o\u{302}\u{300}"];

/// One token of output, as a program might write it at `cols` x `rows`.
fn token(r: &mut Rng, cols: u64, rows: u64, out: &mut String) {
    match r.below(100) {
        0..=24 => {
            out.push_str(r.pick(WORDS));
            out.push(' ');
        }
        25..=29 => out.push_str(&" ".repeat(r.range(1, 8) as usize)),
        30..=36 => (0..r.range(1, 6)).for_each(|_| out.push_str(r.pick(CJK))),
        37..=39 => out.push_str(r.pick(EMOJI)),
        40..=43 => out.push_str(r.pick(MARKED)),
        44..=48 => {
            let n = r.range(30, 320);
            for i in 0..n {
                match r.below(12) {
                    0 => out.push_str(r.pick(CJK)),
                    1 => out.push(' '),
                    _ => out.push((b'a' + (i % 26) as u8) as char),
                }
            }
        }
        49..=52 => out.push('\r'),
        53..=58 => out.push('\n'),
        59..=69 => out.push_str("\r\n"),
        70..=73 => out.push_str(&format!("\x1b[{};{}H", r.range(1, rows + 2), r.range(1, cols + 2))),
        74..=77 => out.push_str(&format!("\x1b[{}{}", r.range(1, 5), r.pick(&["A", "B", "C", "D"]))),
        78..=81 => out.push_str(&format!("\x1b[{}K", r.below(3))),
        82..=83 => out.push_str(&format!("\x1b[{}J", r.pick(&["0", "2", "3"]))),
        // ED 1 from the first column: xterm.js throws on ED 1 at the last column of the last row.
        84 => out.push_str(&format!("\x1b[{};1H\x1b[1J", r.range(1, rows))),
        85..=90 => {
            let sgr = match r.below(9) {
                0 => "0".to_string(),
                1 => "1".to_string(),
                2 => "7".to_string(),
                3 => format!("{}", 30 + r.below(8)),
                4 => format!("{}", 40 + r.below(8)),
                5 => format!("38;5;{}", r.below(256)),
                6 => format!("48;5;{}", r.below(256)),
                7 => format!("48;2;{};{};{}", r.below(256), r.below(256), r.below(256)),
                _ => "49".to_string(),
            };
            out.push_str(&format!("\x1b[{sgr}m"));
        }
        91..=92 => {
            if r.below(3) == 0 {
                out.push_str("\x1b[r");
            } else {
                let top = r.range(1, rows.max(2));
                out.push_str(&format!("\x1b[{};{}r", top, r.range(top, rows + 1)));
            }
        }
        93..=94 => out.push_str(r.pick(&["\x1b[?1049h", "\x1b[?1049l"])),
        _ => out.push_str(r.pick(&["\x1b7", "\x1b8"])),
    }
}

fn size(r: &mut Rng, cols: u64, rows: u64) -> (u64, u64) {
    match r.below(10) {
        // A step or two: wrap points shift by a column, wide chars land on them.
        0..=3 => ((cols as i64 + r.range(0, 6) as i64 - 3).clamp(1, 220) as u64, (rows as i64 + r.range(0, 4) as i64 - 2).clamp(1, 70) as u64),
        4 => (r.range(0, 3), r.range(0, 2)),
        5 => (cols, rows),
        _ => (r.range(2, 220), r.range(1, 70)),
    }
}

/// The scenario of `seed`: an initial size, then writes with 1-12 resizes between them (none with
/// `resizes == Some(0)`).
fn scenario(seed: u64, resizes: Option<u64>) -> Scenario {
    let mut r = Rng::new(seed);
    let (mut cols, mut rows) = (r.range(2, 220), r.range(1, 70));
    if r.below(3) == 0 {
        (cols, rows) = (r.range(2, 40), r.range(1, 12));
    }
    let (c0, r0) = (cols, rows);
    let n = resizes.unwrap_or_else(|| r.range(1, 12));
    let mut steps = Vec::new();
    for i in 0..=n {
        let mut s = String::new();
        for _ in 0..r.range(5, if i == 0 { 400 } else { 120 }) {
            token(&mut r, cols, rows, &mut s);
        }
        steps.push(Step::Write(s.into_bytes()));
        if i < n {
            (cols, rows) = size(&mut r, cols, rows);
            steps.push(Step::Resize(cols as u16, rows as u16));
            (cols, rows) = (cols.max(2), rows.max(1));
        }
    }
    Scenario { name: format!("found-{seed}"), cols: c0 as u16, rows: r0 as u16, steps, expect: Vec::new(), known: None }
}

struct Reference {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Reference {
    fn start() -> Self {
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop/scripts/reflow-scenarios.mjs");
        let mut child = Command::new("node").arg(script).arg("serve").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("node (the reference xterm.js) runs");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self { child, stdin, stdout }
    }

    fn ask(&mut self, req: Value) -> Value {
        let reply = self.try_ask(req);
        assert!(reply.get("error").is_none(), "the reference failed: {}", reply["error"]);
        reply
    }

    /// The reply, which may be `{"error": ...}`: xterm.js itself threw.
    fn try_ask(&mut self, req: Value) -> Value {
        writeln!(self.stdin, "{req}").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        self.stdout.read_line(&mut line).expect("the reference answers");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("reference reply {line:?}: {e}"))
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What a seed came to.
enum Outcome {
    Equal,
    /// The first difference: (step, what, in the snapshot only).
    Differs(usize, Vec<String>, bool),
    /// xterm.js threw on the stream, or its buffer became inconsistent (see `runChecked` in
    /// reflow-scenarios.mjs): every step before that was equal.
    ReferenceThrew(String),
    /// The grid is equal, and the snapshot differs where `snapshot::unwritable` says it must
    /// (Risk 5).
    Unwritable(Vec<Unwritable>),
    /// It draws as the reference, and differs after the continuation only where
    /// `accept::hidden_state` names why.
    Hidden(&'static str),
}

fn run_seed(reference: &mut Reference, s: &Scenario, snapshot: bool) -> Option<(usize, Vec<String>, bool)> {
    match outcome(reference, s, snapshot) {
        Outcome::Differs(step, found, snap) => Some((step, found, snap)),
        _ => None,
    }
}

fn outcome(reference: &mut Reference, s: &Scenario, snapshot: bool) -> Outcome {
    match outcome_inner(reference, s, snapshot) {
        Ok(Ok(None)) => Outcome::Equal,
        Ok(Ok(Some((step, found, snap)))) => Outcome::Differs(step, found, snap),
        Ok(Err(Explained::Unwritable(why))) => Outcome::Unwritable(why),
        Ok(Err(Explained::Hidden(why))) => Outcome::Hidden(why),
        Err(e) => Outcome::ReferenceThrew(e),
    }
}

/// The first difference, if any (`Err`: one explained).
type Found = Result<Option<(usize, Vec<String>, bool)>, Explained>;

/// A snapshot difference explained: an unwritable state, as `snapshot::unwritable` names it, or
/// hidden state after the continuation only (`accept::hidden_state`).
enum Explained {
    Unwritable(Vec<Unwritable>),
    Hidden(&'static str),
}

/// What both terminals are fed after the snapshot is drawn (the continuation check): DECRC, a
/// line-drawing char, SGR 4, then tokens of the generator. State a dump does not show, but what
/// follows does (character sets, the saved cursor's pen, the pen's hidden `extended`), makes them
/// differ. Left out until the snapshot can carry what they show: `accept::CONTINUATION_GAPS`.
fn continuation(s: &Scenario) -> Vec<u8> {
    let mut r = Rng::new(s.name.bytes().fold(0x5eed_c0de, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b))));
    let (mut cols, mut rows) = (u64::from(s.cols), u64::from(s.rows));
    for step in &s.steps {
        if let Step::Resize(c, r) = step {
            (cols, rows) = (u64::from(*c).max(2), u64::from(*r).max(1));
        }
    }
    let mut then = String::from("\x1b8\x1b(0q\x1b(BqX\x1b[4mX\x1b[24m\r\n\tq\tq\r\n");
    for _ in 0..24 {
        token(&mut r, cols, rows, &mut then);
    }
    accept::without_gaps(then.as_bytes())
}

fn outcome_inner(reference: &mut Reference, s: &Scenario, snapshot: bool) -> Result<Found, String> {
    let then = continuation(s);
    let dumps = reference.try_ask(json!({ "scenario": s.to_json(), "then": encode64(&then) }));
    if let Some(e) = dumps.get("error") {
        return Err(e.as_str().unwrap_or("?").lines().next().unwrap_or("").to_string());
    }
    let broken = dumps["broken"].as_u64().map(|b| b as usize);
    let want_then = dumps["then"].as_str().map(str::to_string);
    let dumps: Vec<&str> = dumps["dumps"].as_array().unwrap().iter().map(|d| d.as_str().unwrap()).collect();
    let mut e = Engine::new(s.cols, s.rows);
    for (i, step) in s.steps.iter().enumerate() {
        if broken == Some(i) {
            return Err(format!("xterm.js's buffer became inconsistent at step {i} ({})", step.describe()));
        }
        apply(&mut e, step);
        let mut found = compare(&e, &Expect::from_dump(dumps[i]));
        if !found.is_empty() {
            if !e.cold().is_empty() {
                found.push(format!("(the engine holds {} cold lines)", e.cold().line_count()));
            }
            return Ok(Ok(Some((i, found, false))));
        }
    }
    if !snapshot {
        return Ok(Ok(None));
    }
    // The snapshot, drawn at the final size in a fresh xterm.js, equals the reference's buffer.
    let mut snap = Vec::new();
    e.snapshot(&mut snap);
    let (cols, rows) = (alacritty_terminal::grid::Dimensions::columns(e.term()), alacritty_terminal::grid::Dimensions::screen_lines(e.term()));
    let drawn = reference.try_ask(json!({ "snapshot": encode64(&snap), "cols": cols, "rows": rows, "then": encode64(&then) }));
    let last = s.steps.len() - 1;
    if let Some(e) = drawn.get("error") {
        return Ok(Ok(Some((last, vec![format!("xterm.js threw drawing the snapshot: {e}")], true))));
    }
    let (drawn, drawn_then) = (drawn["dump"].as_str().unwrap(), drawn["then"].as_str().unwrap());
    let want = dumps[dumps.len() - 1];
    // Each difference must be where a reason `snapshot::unwritable` names predicts it, and each
    // reason must predict one (`common/accept.rs`).
    let reasons = unwritable_where(e.term(), e.cold());
    let verdict = accept::explain(want, drawn, &reasons, true);
    let mut found = verdict.unexplained;
    if !verdict.idle.is_empty() {
        found.push(format!("snapshot::unwritable names {:?}, yet nothing differs where they predict", verdict.idle));
    }
    if found.is_empty() && !reasons.is_empty() {
        let mut named: Vec<Unwritable> = reasons.iter().map(|r| r.0).collect();
        named.dedup();
        return Ok(Err(Explained::Unwritable(named)));
    }
    if found.is_empty() {
        // The continuation: the engine fed it too must still be the reference, and the snapshot
        // drawn and fed it as well.
        let want_then = want_then.expect("the reference's dump after the continuation");
        let hidden = accept::hidden_state(&e, s.steps.iter().any(|st| matches!(st, Step::Resize(..))));
        apply(&mut e, &Step::Write(then));
        let engine_then = compare(&e, &Expect::from_dump(&want_then));
        if !engine_then.is_empty() {
            found.push("after the continuation, the engine's grid differs:".into());
            found.extend(engine_then);
        } else {
            let after = accept::explain(&want_then, drawn_then, &accept::continuation_spots(&e), true).unexplained;
            if let Some(why) = hidden.filter(|_| !after.is_empty()) {
                return Ok(Err(Explained::Hidden(why)));
            }
            if !after.is_empty() {
                found.push("after the continuation, the snapshot drawn differs:".into());
                found.extend(after);
            }
        }
    }
    if !found.is_empty() {
        found.insert(0, format!("the snapshot drawn in xterm.js differs ({} reasons named: {:?})", reasons.len(), reasons.iter().map(|r| r.0).collect::<Vec<_>>()));
        found.push(format!("snapshot: {:?}", String::from_utf8_lossy(&snap)));
        return Ok(Ok(Some((last, found, true))));
    }
    Ok(Ok(None))
}

/// Seeds (of the default generator, with resizes) whose snapshot differs in the cold history,
/// where `snapshot::unwritable` (which reads the grid, not the cold text) cannot name it, each with
/// why (docs/plans/2026-11-23-headless-vt.md, Risk 5). Each must still differ in the snapshot
/// only: one that starts to match fails, and its entry goes.
const SNAPSHOT_PINNED: &[(u64, &str)] = &[
    (47, COLD_PLACEHOLDER),
    (1345, COLD_PLACEHOLDER),
];

const COLD_PLACEHOLDER: &str = "cold: the plain null cell xterm.js's reflow leaves before a wide char it wraps is drawn with the wide char's pen (the cold text leaves the placeholder out; printing the wide char makes it again, with its pen)";

fn env(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

#[test]
#[ignore = "needs node and apps/desktop/node_modules; run with --ignored (G9: 2 000 seeds)"]
fn random_streams_and_resizes_match_xterm_js() {
    let (first, count) = (env("KAAVA_FUZZ_FIRST", 1), env("KAAVA_FUZZ_SEEDS", 2_000));
    let resizes = std::env::var("KAAVA_FUZZ_RESIZES").ok().and_then(|v| v.parse().ok());
    let snapshot = std::env::var_os("KAAVA_FUZZ_NO_SNAPSHOT").is_none();
    let next = AtomicU64::new(first);
    let failures = Mutex::new(Vec::new());
    let threw = Mutex::new(Vec::new());
    let known_seeds = Mutex::new(Vec::<(u64, String)>::new());
    let unwritable_seeds = Mutex::new(Vec::<(u64, Vec<Unwritable>)>::new());
    let hidden_seeds = Mutex::new(std::collections::BTreeMap::<&str, usize>::new());
    let started = Instant::now();
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let mut reference = Reference::start();
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + count {
                        break;
                    }
                    let s = scenario(seed, resizes);
                    let result = outcome(&mut reference, &s, snapshot);
                    if let Outcome::ReferenceThrew(e) = result {
                        threw.lock().unwrap().push((seed, e));
                        continue;
                    }
                    let cold_pin = SNAPSHOT_PINNED.iter().find(|p| p.0 == seed && resizes.is_none() && snapshot);
                    if let Some((_, why)) = cold_pin {
                        if matches!(result, Outcome::Differs(_, _, true)) {
                            known_seeds.lock().unwrap().push((seed, why.to_string()));
                        } else {
                            failures.lock().unwrap().push((seed, true, format!("found-{seed}: pinned in SNAPSHOT_PINNED ({why}), it no longer differs in the snapshot only")));
                        }
                        continue;
                    }
                    if let Outcome::Hidden(why) = result {
                        *hidden_seeds.lock().unwrap().entry(why).or_default() += 1;
                        continue;
                    }
                    if let Outcome::Unwritable(why) = result {
                        unwritable_seeds.lock().unwrap().push((seed, why));
                        continue;
                    }
                    // A seed pinned as a known difference (`known` in its found-<seed>.json, with
                    // why) still differs exactly there: reported, not failed, the file kept.
                    let at = reflow::fixtures().join("reflow").join(format!("found-{seed}.json"));
                    let pinned = at.exists().then(|| Scenario::load(&at).known).flatten();
                    if let (Outcome::Differs(step, _, false), Some((known, why))) = (&result, &pinned)
                        && step == known
                    {
                        known_seeds.lock().unwrap().push((seed, why.clone()));
                        continue;
                    }
                    if let Outcome::Differs(step, found, in_snapshot) = result {
                        // Grid differences become regression scenarios (with the reference's
                        // expectations); snapshot-only ones are reported.
                        if !in_snapshot && resizes != Some(0) {
                            let recorded = reference.ask(json!({ "record": s.to_json() }));
                            let at = reflow::fixtures().join("reflow").join(format!("found-{seed}.json"));
                            std::fs::write(&at, serde_json::to_string_pretty(&recorded["scenario"]).unwrap() + "\n").unwrap();
                        }
                        let report = reflow::report(&s, step, &found);
                        println!("{} {report}", if in_snapshot { "SNAPSHOT" } else { "GRID" });
                        failures.lock().unwrap().push((seed, in_snapshot, report));
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by_key(|f| f.0);
    let mut threw = threw.into_inner().unwrap();
    threw.sort();
    let mut known_seeds = known_seeds.into_inner().unwrap();
    known_seeds.sort();
    let unwritable_seeds = unwritable_seeds.into_inner().unwrap();
    let mut tally = std::collections::BTreeMap::<Unwritable, usize>::new();
    for (_, why) in &unwritable_seeds {
        why.iter().for_each(|w| *tally.entry(*w).or_default() += 1);
    }
    let grid = failures.iter().filter(|f| !f.1).count();
    println!(
        "{count} seeds from {first} in {:.1} s: {grid} differ in the grid, {} in the snapshot only; after the continuation only where `accept::hidden_state` names why: {:?}; {} in the snapshot where it cannot be written (Risk 5; seeds per reason, a seed may have several: {tally:?}); {} known (pinned in fixtures/reflow, or SNAPSHOT_PINNED): {:?}; xterm.js threw or became inconsistent on {}: {:?}",
        started.elapsed().as_secs_f64(),
        failures.len() - grid,
        hidden_seeds.lock().unwrap(),
        unwritable_seeds.len(),
        known_seeds.len(),
        known_seeds.iter().map(|k| k.0).collect::<Vec<_>>(),
        threw.len(),
        threw
    );
    let shown: Vec<&str> = failures.iter().take(40).map(|f| f.2.as_str()).collect();
    assert!(failures.is_empty(), "{} of {count} seeds differ from xterm.js (seeds {:?}):\n\n{}", failures.len(), failures.iter().map(|f| f.0).collect::<Vec<_>>(), shown.join("\n\n"));
}

/// Writes `fixtures/reflow/found-<seed>.json`, with the reference's expectations, for each seed of
/// `KAAVA_FUZZ_RECORD` (comma-separated): seeds that once differed, kept as regression scenarios.
#[test]
#[ignore = "fixture tool: KAAVA_FUZZ_RECORD=<seed>,<seed>,..."]
fn record() {
    let mut reference = Reference::start();
    for seed in std::env::var("KAAVA_FUZZ_RECORD").unwrap_or_default().split(',').filter_map(|s| s.trim().parse().ok()) {
        let s = scenario(seed, None);
        let recorded = reference.ask(json!({ "record": s.to_json() }));
        let at = reflow::fixtures().join("reflow").join(format!("found-{seed}.json"));
        std::fs::write(&at, serde_json::to_string_pretty(&recorded["scenario"]).unwrap() + "
").unwrap();
    }
}

/// For triage: the scenario of `KAAVA_FUZZ_SNAPAT=<seed>,<step>` and the engine's snapshot after
/// that step, written to `KAAVA_FUZZ_DUMPS` (`<seed>.json`, `<seed>-<step>.snap`).
#[test]
#[ignore = "triage tool: KAAVA_FUZZ_SNAPAT=<seed>,<step> KAAVA_FUZZ_DUMPS=<dir>"]
fn snapshot_at() {
    let spec = std::env::var("KAAVA_FUZZ_SNAPAT").unwrap_or_default();
    let Some((seed, step)) = spec.split_once(',').and_then(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<usize>().ok()?))) else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os("KAAVA_FUZZ_DUMPS").expect("KAAVA_FUZZ_DUMPS"));
    let s = scenario(seed, None);
    let mut e = Engine::new(s.cols, s.rows);
    s.steps[..=step].iter().for_each(|st| apply(&mut e, st));
    let mut snap = Vec::new();
    e.snapshot(&mut snap);
    std::fs::write(dir.join(format!("{seed}.json")), serde_json::to_string(&s.to_json()).unwrap()).unwrap();
    std::fs::write(dir.join(format!("{seed}-{step}.snap")), snap).unwrap();
    std::fs::write(dir.join(format!("{seed}.then")), continuation(&s)).unwrap();
}

/// For triage: the shortest prefix of the first failing write of seed `KAAVA_FUZZ_MINIMIZE`.
#[test]
#[ignore = "triage tool: KAAVA_FUZZ_MINIMIZE=<seed>"]
fn minimize() {
    let seed = env("KAAVA_FUZZ_MINIMIZE", 0);
    let resizes = std::env::var("KAAVA_FUZZ_RESIZES").ok().and_then(|v| v.parse().ok());
    let mut s = scenario(seed, resizes);
    let mut reference = Reference::start();
    let Some((step, _, _)) = run_seed(&mut reference, &s, false) else {
        println!("seed {seed} passes");
        return;
    };
    s.steps.truncate(step + 1);
    let Step::Write(bytes) = s.steps[step].clone() else {
        let found = run_seed(&mut reference, &s, false).map(|f| f.1).unwrap_or_default();
        let before = if step > 0 { s.steps[step - 2..step].iter().map(Step::describe).collect::<Vec<_>>().join(", ") } else { String::new() };
        println!("seed {seed} first differs after a resize (step {step}: {}; before: {before})
{}", s.steps[step].describe(), found.join("
"));
        if let Some(dir) = std::env::var_os("KAAVA_FUZZ_DUMPS") {
            let dir = PathBuf::from(dir);
            let dumps = reference.ask(json!({ "scenario": s.to_json() }));
            let d = dumps["dumps"].as_array().unwrap();
            let mut e = Engine::new(s.cols, s.rows);
            s.steps[..step].iter().for_each(|st| apply(&mut e, st));
            std::fs::write(dir.join(format!("{seed}.before")), kaava_supervisor::engine::canonical::dump(&e)).unwrap();
            std::fs::write(dir.join(format!("{seed}.refbefore")), d[step - 1].as_str().unwrap()).unwrap();
            apply(&mut e, &s.steps[step]);
            std::fs::write(dir.join(format!("{seed}.eng")), kaava_supervisor::engine::canonical::dump(&e)).unwrap();
            std::fs::write(dir.join(format!("{seed}.ref")), d[step].as_str().unwrap()).unwrap();
            std::fs::write(dir.join(format!("{seed}.json")), serde_json::to_string(&s.to_json()).unwrap()).unwrap();
        }
        return;
    };
    let fails = |s: &mut Scenario, n: usize, reference: &mut Reference| {
        s.steps[step] = Step::Write(bytes[..n].to_vec());
        run_seed(reference, s, false)
    };
    let text = String::from_utf8(bytes.clone()).unwrap();
    let cuts: Vec<usize> = text.char_indices().map(|(i, _)| i).skip(1).chain([bytes.len()]).collect();
    let (mut lo, mut hi) = (0, cuts.len() - 1);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if fails(&mut s, cuts[mid], &mut reference).is_some() {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    let hi = cuts[hi];
    let found = fails(&mut s, hi, &mut reference).map(|f| f.1).unwrap_or_default();
    // Both whole dumps, for a closer look.
    if let Some(dir) = std::env::var_os("KAAVA_FUZZ_DUMPS") {
        let dumps = reference.ask(json!({ "scenario": s.to_json() }));
        let last = dumps["dumps"].as_array().unwrap().last().unwrap().as_str().unwrap().to_string();
        let mut e = Engine::new(s.cols, s.rows);
        s.steps.iter().for_each(|step| apply(&mut e, step));
        let dir = PathBuf::from(dir);
        std::fs::write(dir.join(format!("{seed}.ref")), last).unwrap();
        std::fs::write(dir.join(format!("{seed}.eng")), kaava_supervisor::engine::canonical::dump(&e)).unwrap();
        std::fs::write(dir.join(format!("{seed}.json")), serde_json::to_string(&s.to_json()).unwrap()).unwrap();
    }
    let prior: Vec<String> = s.steps[..step].iter().map(Step::describe).collect();
    println!("seed {seed}, {} {}x{} {:?}, step {step}: fails at {hi} of {} bytes; tail {:?}
{}", s.name, s.cols, s.rows, prior, bytes.len(), String::from_utf8_lossy(&bytes[hi.saturating_sub(120)..hi]), found.join("
"));
}

#[test]
fn the_generator_is_deterministic_and_round_trips_through_json() {
    let (a, b) = (scenario(7, None), scenario(7, None));
    assert_eq!(a.to_json(), b.to_json());
    let back: Vec<Vec<u8>> = a.to_json()["steps"].as_array().unwrap().iter().filter_map(|s| s["write"].as_str().map(decode64)).collect();
    let orig: Vec<Vec<u8>> = a.steps.iter().filter_map(|s| if let Step::Write(b) = s { Some(b.clone()) } else { None }).collect();
    assert_eq!(back, orig);
    assert!(a.steps.iter().any(|s| matches!(s, Step::Resize(..))));
}
