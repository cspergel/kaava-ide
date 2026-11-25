//! Where the console host and the session's terminal put the cursor after the same text.
//!
//! OpenConsole 1.25 passes a program's text through unchanged, so the terminal (Kaava's engine and
//! xterm.js 6 + unicode11, which agree: G10) moves its cursor by its own widths. But the host keeps
//! a cursor of its own, measured by its `--textMeasurement` mode, and uses it for everything it
//! works out itself: a program's cursor queries and moves through the console API (PSReadLine's
//! redraw, `[Console]::CursorLeft`) become VT at the host's columns. Where the two disagree, such
//! a program draws in the wrong place. docs/research/2026-11-24-platform-optimization.md §1.
#[allow(dead_code)]
#[path = "helpers/width.rs"]
mod width;

use std::{sync::mpsc, time::Duration};

use kaava_supervisor::{conpty, engine::Engine, pty};

fn bundled_conpty() {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
}

fn spec() -> pty::SpawnSpec {
    pty::SpawnSpec {
        program: env!("CARGO_BIN_EXE_kaava-test-width").into(),
        args: vec![],
        cwd: std::env::temp_dir(),
        cols: 80,
        rows: 24,
        env: None,
        restored: None,
    }
}

/// The host's column after each case, from a console created with `flags` (`None`: a session's
/// own, restored or not).
fn console_columns(flags: Option<u32>, restored: bool) -> Vec<i32> {
    let (tx, rx) = mpsc::channel();
    let mut spec = spec();
    spec.restored = restored.then_some((1, 1));
    let on_output = move |b: &[u8]| drop(tx.send(b.to_vec()));
    let h = match flags {
        Some(flags) => pty::spawn_with_flags(&spec, flags, on_output, |_| {}),
        None => pty::spawn(&spec, on_output, |_| {}),
    }
    .expect("spawn");
    let mut out = Vec::new();
    while !String::from_utf8_lossy(&out).contains("width-done") {
        out.extend(rx.recv_timeout(Duration::from_secs(30)).expect("the width helper said nothing"));
    }
    pty::kill_all(&[&h]);
    let text = String::from_utf8_lossy(&out);
    let mut cols = vec![i32::MIN; width::CASES.len()];
    for line in text.split(['\r', '\n']) {
        let mut f = line.split_whitespace();
        if let (Some("width"), Some(i), Some(x)) = (f.next(), f.next(), f.next())
            && let (Ok(i), Ok(x)) = (i.parse::<usize>(), x.parse::<i32>())
        {
            cols[i] = x;
        }
    }
    assert!(!cols.contains(&i32::MIN), "missing results in {text:?}");
    cols
}

/// The engine's (and so xterm.js's) column after each case.
fn terminal_columns() -> Vec<i32> {
    width::CASES
        .iter()
        .map(|(_, text)| {
            let mut e = Engine::new(80, 24);
            e.feed(format!("\r\x1b[2K{text}").as_bytes());
            e.cursor_report().1 as i32 - 1
        })
        .collect()
}

const MODES: [(&str, u32); 4] = [
    ("none", 0),
    ("graphemes", conpty::GLYPH_WIDTH_GRAPHEMES),
    ("wcswidth", conpty::GLYPH_WIDTH_WCSWIDTH),
    ("console", conpty::GLYPH_WIDTH_CONSOLE),
];

/// The probe: every mode's columns against the terminal's, as a table. Run with
/// `cargo test --test glyph_width -- --ignored --nocapture`.
#[test]
#[ignore]
fn glyph_width_probe() {
    bundled_conpty();
    let terminal = terminal_columns();
    let modes: Vec<(&str, Vec<i32>)> = MODES.iter().map(|&(name, flags)| (name, console_columns(Some(flags), false))).collect();
    println!("| case | terminal (engine = xterm.js unicode11) | {} |", modes.iter().map(|m| m.0).collect::<Vec<_>>().join(" | "));
    for (i, (name, _)) in width::CASES.iter().enumerate() {
        let cells: Vec<String> =
            modes.iter().map(|(_, c)| if c[i] == terminal[i] { format!("{}", c[i]) } else { format!("**{}**", c[i]) }).collect();
        println!("| {name} | {} | {} |", terminal[i], cells.join(" | "));
    }
    let agree: Vec<String> =
        modes.iter().map(|(_, c)| format!("{}", c.iter().zip(&terminal).filter(|(a, b)| a == b).count())).collect();
    println!("| agree (of {}) | | {} |", terminal.len(), agree.join(" | "));
}

/// The one case where wcswidth and unicode11 differ: a conjoining jamo vowel and final are 1 column
/// each to the host, 0 to the terminal.
const KNOWN: [&str; 1] = ["Hangul jamo L V T"];

/// A session's console (new or restored) puts the cursor where its terminal does, on every case
/// but [`KNOWN`]. Under graphemes (OpenConsole's default, and the old sessions' mode) 8 others
/// differ instead: VS16, a skin tone, ZWJ sequences, a keycap, an Indic conjunct.
#[test]
fn a_sessions_console_host_measures_text_as_its_terminal_does() {
    bundled_conpty();
    let terminal = terminal_columns();
    for restored in [false, true] {
        let console = console_columns(None, restored);
        let differ: Vec<_> = width::CASES
            .iter()
            .zip(console.iter().zip(&terminal))
            .filter(|(_, (c, t))| c != t)
            .map(|((name, _), (c, t))| format!("{name}: host {c}, terminal {t}"))
            .collect();
        let unknown: Vec<_> = differ.iter().filter(|d| !KNOWN.iter().any(|k| d.starts_with(k))).collect();
        assert!(unknown.is_empty(), "restored {restored}: the host's cursor is not the terminal's: {unknown:?}");
        assert_eq!(differ.len(), KNOWN.len(), "restored {restored}: a known difference is gone: {differ:?}");
    }
}
