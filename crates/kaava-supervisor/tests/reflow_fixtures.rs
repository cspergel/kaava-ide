//! The engine resizes as xterm.js 6.0.0 does (patch P7; docs/plans/2026-11-23-headless-vt.md,
//! Task 6, gate G9). Each scenario in `fixtures/reflow/*.json` holds a reference xterm.js's state
//! after every step (`apps/desktop/scripts/reflow-scenarios.mjs`, rechecked against the installed
//! xterm.js by `apps/desktop/src/reflow.fixtures.test.ts`): the targeted cases, the recorded
//! sessions through two resize sequences, and every seed the fuzz (`tests/reflow_fuzz.rs`) found.
//! Here each is replayed into an `Engine` and compared after every step. The engine's snapshot
//! after the last step is committed beside it (`<name>.snap`): the TypeScript test draws it into a
//! fresh xterm.js and holds it to the reference's whole buffer, cold history included.
#[path = "common/reflow.rs"]
mod reflow;

use std::path::PathBuf;

use reflow::{Scenario, check, report};

fn scenarios() -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(reflow::fixtures().join("reflow"))
        .expect("fixtures/reflow")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    all.sort();
    assert!(all.len() >= 21, "the 15 targeted scenarios and the 6 recorded ones are committed");
    all
}

#[test]
fn every_scenario_reflows_as_xterm_js() {
    let mut failed = Vec::new();
    for path in scenarios() {
        let s = Scenario::load(&path);
        if let Err((step, found)) = check(&s) {
            failed.push(report(&s, step, &found));
        }
    }
    assert!(failed.is_empty(), "{} scenario(s) differ from xterm.js:\n\n{}\n\n(the reference's dump at a step: node apps/desktop/scripts/reflow-scenarios.mjs show <file> <step>)", failed.len(), failed.join("\n\n"));
}

#[test]
fn snapshots_after_resizes_are_the_committed_ones() {
    let update = std::env::var_os("KAAVA_UPDATE_FIXTURES").is_some_and(|v| v == "1");
    let mut changed = Vec::new();
    for path in scenarios() {
        let s = Scenario::load(&path);
        // A scenario with a known difference stops being compared there (and has no snapshot).
        if s.known.is_some() {
            continue;
        }
        let mut e = kaava_supervisor::engine::Engine::new(s.cols, s.rows);
        s.steps.iter().for_each(|step| reflow::apply(&mut e, step));
        let mut snap = Vec::new();
        e.snapshot(&mut snap);
        let at = path.with_extension("snap");
        if update {
            std::fs::write(&at, &snap).unwrap();
        } else if std::fs::read(&at).ok() != Some(snap) {
            changed.push(s.name);
        }
    }
    assert!(changed.is_empty(), "the engine's snapshot changed for {changed:?}: if that is intended, rerun with KAAVA_UPDATE_FIXTURES=1, then `pnpm test reflow.fixtures`");
}

/// G13: an engine resize, under the sessions lock in a supervisor, takes at most 3 ms with a full
/// hot history, at 120 <-> 80 columns (and at 40 <-> 60, where the hot part holds ~1 500 rows).
#[test]
#[ignore = "release-mode timing (G13): cargo test --release --test reflow_fixtures -- --ignored"]
fn engine_resize_with_full_hot_history_is_under_3_ms() {
    use alacritty_terminal::grid::Dimensions;
    use kaava_supervisor::engine::{Engine, hot_lines};
    for (wide, narrow) in [(120u16, 80u16), (60, 40)] {
        let mut e = Engine::new(wide, 30);
        // Wrapped lines of text with wide chars and colour: every line reflows on every resize.
        let mut line = String::new();
        for i in 0..150 {
            line.push_str(match i % 9 {
                0 => "\x1b[31m日本\x1b[0m",
                1 => " ",
                _ => "word",
            });
        }
        for n in 0..4_000 {
            e.feed(format!("{n} {line}\r\n").as_bytes());
        }
        let mut worst = std::time::Duration::ZERO;
        let mut rows = 0;
        for i in 0..20 {
            let cols = if i % 2 == 0 { narrow } else { wide };
            rows = rows.max(e.term().grid().history_size() + 30);
            let t = std::time::Instant::now();
            e.resize(cols, 30);
            worst = worst.max(t.elapsed());
        }
        println!("{wide} <-> {narrow}: up to {rows} rows (hot_lines {} / {}), slowest resize {worst:?}", hot_lines(wide as usize, 30), hot_lines(narrow as usize, 30));
        assert!(worst <= std::time::Duration::from_millis(3), "{wide} <-> {narrow}: a resize took {worst:?} (G13: 3 ms)");
        assert!(e.term().grid().history_size() > 0);
    }
}
