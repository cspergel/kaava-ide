//! Kaava's patches to the vendored alacritty_terminal and vte (P1-P6; see
//! `vendor/alacritty_terminal/0.26.0/README.md` and `vendor/vte/0.15.0/README.md`).
use alacritty_terminal::{
    event::VoidListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{
        Config, Term,
        cell::{Cell, Flags},
        test::TermSize,
    },
    vte::ansi::{Processor, Timeout},
};

// Only the counting allocator: `common/mod.rs` is the other test binaries' shared code.
mod common {
    pub mod alloc;
}
#[path = "common/differential.rs"]
mod differential;

#[derive(Default)]
struct NoSync;
impl Timeout for NoSync {
    fn set_timeout(&mut self, _: std::time::Duration) {}
    fn clear_timeout(&mut self) {}
    fn pending_timeout(&self) -> bool {
        false
    }
}

fn term(history: usize) -> (Term<VoidListener>, Processor<NoSync>) {
    let cfg = Config { scrolling_history: history, ..Config::default() };
    (Term::new(cfg, &TermSize::new(120, 30), VoidListener), Processor::new())
}

#[test]
fn p5_a_processor_does_not_preallocate_the_sync_buffer() {
    let live = common::alloc::measure(Processor::<NoSync>::new);
    assert!(live < 64 * 1024, "Processor::new holds {live} bytes (was 2 MiB)");
}

#[test]
fn p1_history_rows_are_allocated_in_small_steps() {
    let (mut t, mut p) = term(2_000);
    let grown = common::alloc::measure_growth(|| p.advance(&mut t, &b"x\r\n".repeat(31))); // the first history rows
    assert_eq!(t.grid().history_size(), 2);
    assert!(grown < 100 * 3_000, "the first history rows allocated {grown} bytes (was ~2.9 MB)");
}

#[test]
fn p2_scroll_region_title_main_grid_and_cursor_style_are_readable() {
    let (mut t, mut p) = term(100);
    assert_eq!(t.cursor_style_set(), None);
    assert_eq!(t.title(), None);
    p.advance(&mut t, b"main\x1b]2;hello\x07\x1b[5 q\x1b[3;18r\x1b[?1049halt\x1b(0\x0e");
    assert_eq!(t.scroll_region(), Line(2)..Line(18));
    assert_eq!(t.title(), Some("hello"));
    assert_eq!(t.main_grid()[Line(0)][Column(0)].c, 'm');
    assert_eq!(t.grid()[Line(0)][Column(0)].c, 'a', "the active grid is the alternate one");
    assert!(t.cursor_style_set().is_some());
    assert_eq!(t.active_charset(), alacritty_terminal::vte::ansi::CharsetIndex::G1, "SO selects G1");
    p.advance(&mut t, b"\x1b[?1049l");
    assert_eq!(t.main_grid()[Line(0)][Column(0)].c, 'm', "back on the main screen, main_grid is the active one");
}

#[test]
fn p3_the_configured_width_function_decides_cell_widths() {
    fn all_narrow(_: char) -> Option<usize> {
        Some(1)
    }
    let cfg = Config { char_width: all_narrow, ..Config::default() };
    let (mut t, mut p) = (Term::new(cfg, &TermSize::new(120, 30), VoidListener), Processor::<NoSync>::new());
    p.advance(&mut t, "日x".as_bytes());
    assert_eq!(t.grid().cursor.point.column.0, 2);
    // The default is unicode-width's, as upstream.
    let (mut t, mut p) = term(0);
    p.advance(&mut t, "日x".as_bytes());
    assert_eq!(t.grid().cursor.point.column.0, 3);
}

#[test]
fn p4_drain_history_hands_over_the_oldest_whole_lines() {
    let (mut t, mut p) = term(1_000);
    for n in 0..100 {
        p.advance(&mut t, format!("line {n}\r\n").as_bytes());
    }
    let mut drained = Vec::new();
    t.drain_history(40, |row, continues| drained.push((row[Column(5)].c, continues)));
    assert_eq!(t.grid().history_size(), 40);
    assert_eq!((drained.len(), drained[0], drained[30]), (31, ('0', false), ('3', false))); // 71 in history, oldest first
    assert_eq!(t.grid()[Line(-40)][Column(5)].c, '3', "line 31 is now the oldest");
    assert_eq!(t.grid()[Line(-40)][Column(6)].c, '1');
    // Nothing to drain: a no-op.
    t.drain_history(40, |_, _| panic!("nothing is older than the newest 40"));
    assert_eq!(t.grid().history_size(), 40);
    // A logical line is never split: a 3-row wrapped line straddling the cut goes whole.
    let (mut t, mut p) = term(1_000);
    p.advance(&mut t, format!("{}\r\n", "w".repeat(300)).as_bytes());
    for n in 0..60 {
        p.advance(&mut t, format!("line {n}\r\n").as_bytes());
    }
    let keep = t.grid().history_size() - 2; // the cut would fall inside the wrapped line
    let mut continues = Vec::new();
    t.drain_history(keep, |_, c| continues.push(c));
    assert_eq!(t.grid().history_size(), keep - 1, "the line's last row went with its first two");
    assert_eq!(continues, [true, true, false]);
}

#[test]
fn p6_written_blink_overline_and_sgr21_are_kept_in_24_byte_cells() {
    assert_eq!(std::mem::size_of::<Cell>(), 24);
    let (mut t, mut p) = term(0);
    // Column 10 is written first, then erased by the EL.
    p.advance(&mut t, b"xxxxxxxxxxxx\ra \x1b[5mb\x1b[25m\x1b[53mc\x1b[55m\x1b[21md\x1b[24m\x1b[K");
    let row = &t.grid()[Line(0)];
    assert!(row[Column(1)].flags.contains(Flags::WRITTEN), "a written space has content");
    assert!(!row[Column(10)].flags.contains(Flags::WRITTEN), "an erased cell has none");
    assert!(!row[Column(30)].flags.contains(Flags::WRITTEN), "nor a cell never written");
    assert!(row[Column(2)].flags.contains(Flags::BLINK));
    assert!(!row[Column(3)].flags.contains(Flags::BLINK), "SGR 25 ends blink");
    assert!(row[Column(3)].flags.contains(Flags::OVERLINE));
    assert!(!row[Column(4)].flags.contains(Flags::OVERLINE), "SGR 55 ends overline");
    assert!(row[Column(4)].flags.contains(Flags::DOUBLE_UNDERLINE), "SGR 21 is a double underline, as in xterm.js");
    // SGR 21 no longer cancels bold; a wide char's spacer is not written.
    p.advance(&mut t, "\r\n\x1b[1m\x1b[21mB\x1b[0m日".as_bytes());
    let row = &t.grid()[Line(1)];
    assert!(row[Column(0)].flags.contains(Flags::BOLD));
    assert!(row[Column(1)].flags.contains(Flags::WRITTEN | Flags::WIDE_CHAR));
    assert!(!row[Column(2)].flags.contains(Flags::WRITTEN));
}

#[test]
fn p9_a_char_after_a_utf8_sequence_split_between_calls_is_kept() {
    // U+0323 split after its first byte; the next call holds its last byte, an 'n' and the first
    // byte of another mark. Upstream vte took the 'n' as part of the split character and dropped it
    // (found by the reflow fuzz, seed 1366, at a 1 KiB parse step).
    let (mut t, mut p) = term(0);
    p.advance(&mut t, b"a\xcc");
    p.advance(&mut t, b"\xa3n\xcc");
    p.advance(&mut t, b"\x83");
    let row = &t.grid()[Line(0)];
    assert_eq!((row[Column(0)].c, row[Column(1)].c), ('a', 'n'));
    assert_eq!(row[Column(1)].zerowidth(), Some(&['\u{303}'][..]));
    assert_eq!(t.grid().cursor.point.column.0, 2);
}

/// Every row of `grid`: the cells at or past `occ` all equal its last cell (P10's contract).
fn check_occ(grid: &alacritty_terminal::grid::Grid<Cell>, what: &str) {
    for y in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
        let row = &grid[Line(y)];
        let (occ, len) = (row.occ(), row.len());
        if let Some(x) = (occ..len).find(|&x| row[Column(x)] != row[Column(len - 1)]) {
            panic!("{what}: row {y} (occ {occ}, len {len}): cell {x} differs from the last one");
        }
    }
}

#[test]
fn p10_cells_past_occ_equal_the_last_cell_through_printing_erasing_and_reflow() {
    use differential::{Alphabet, Rng, seeded};
    use kaava_supervisor::engine::Engine;
    for seed in 0..400 {
        for alphabet in [Alphabet::Settled, Alphabet::All] {
            let case = seeded(seed, alphabet);
            let mut r = Rng::new(seed ^ 0x5eed);
            let mut e = Engine::new(case.cols, case.rows);
            // The stream in pieces, a resize (P7's reflow, `set_len`) between some of them.
            for (i, part) in case.stream.chunks(97).enumerate() {
                e.feed(part);
                if i % 3 == 2 {
                    e.resize(2 + r.below(60) as u16, 1 + r.below(12) as u16);
                }
                let what = format!("seed {seed} {alphabet:?}, after part {i}");
                check_occ(e.term().grid(), &what);
                check_occ(e.term().main_grid(), &what);
            }
        }
    }
}

/// The engine's state as canonical text and its snapshot.
fn state(e: &kaava_supervisor::engine::Engine) -> (String, Vec<u8>) {
    let mut snap = Vec::new();
    e.snapshot(&mut snap);
    (kaava_supervisor::engine::canonical::dump(e), snap)
}

#[test]
fn p14_a_utf8_c1_control_split_between_feeds_is_the_same_control() {
    use kaava_supervisor::engine::Engine;
    // Every two-byte C1 introducer and terminator, in the ground state and in strings.
    let streams: [&str; 8] = [
        "ab\u{9b}5Cx\u{9b}31mred",
        "ab\u{9b}6n",
        "\u{9d}2;title\u{9c}after",
        "\x1b]2;t\u{9c}x",
        "\u{90}qdata\u{9c}z",
        "x\u{85}y\u{84}z\u{88}",
        "\u{98}sos\u{9c}after\u{9e}pm\u{9c}\u{9f}apc\u{9c}!",
        "\x1b]8;;http://e/\u{9c}link\x1b]8;;\u{9c}",
    ];
    for s in streams {
        let whole = {
            let mut e = Engine::new(10, 3);
            e.feed(s.as_bytes());
            state(&e)
        };
        for at in 1..s.len() {
            let mut e = Engine::new(10, 3);
            e.feed(&s.as_bytes()[..at]);
            e.feed(&s.as_bytes()[at..]);
            assert!(state(&e) == whole, "{s:?} split at byte {at}:\n{}\nwhole:\n{}", state(&e).0, whole.0);
        }
    }
    // The case the CPR fixture found: CSI 6n split after its first byte moves no cursor.
    let mut e = Engine::new(10, 3);
    e.feed(b"ab\xc2");
    e.feed(b"\x9b6n");
    assert_eq!(e.cursor_report(), (1, 3));
}

#[test]
fn the_same_stream_in_any_chunks_gives_the_same_state() {
    // xterm.js ends a print run at the end of every write, and the supervisor's chunks are not the
    // client's writes: the engine's state must not depend on where a stream is cut.
    use differential::{Alphabet, Rng, seeded};
    use kaava_supervisor::engine::Engine;
    for seed in 0..600 {
        for alphabet in [Alphabet::Settled, Alphabet::All] {
            let case = seeded(seed, alphabet);
            let whole = {
                let mut e = Engine::new(case.cols, case.rows);
                e.feed(&case.stream);
                state(&e)
            };
            let mut r = Rng::new(seed ^ 0xc4u64);
            let mut e = Engine::new(case.cols, case.rows);
            let mut at = 0;
            while at < case.stream.len() {
                let n = match r.below(4) {
                    0 => 1,
                    1 => 1 + r.below(4) as usize,
                    _ => 1 + r.below(200) as usize,
                };
                let end = (at + n).min(case.stream.len());
                e.feed(&case.stream[at..end]);
                at = end;
            }
            let chunked = state(&e);
            assert!(chunked.0 == whole.0, "seed {seed} {alphabet:?}: the grid differs fed in chunks:\n{}\nwhole:\n{}", chunked.0, whole.0);
            assert!(chunked.1 == whole.1, "seed {seed} {alphabet:?}: the snapshot differs fed in chunks");
        }
    }
}

#[test]
fn p16_within_a_print_run_a_wide_char_left_of_the_cursor_stays() {
    // xterm.js's `print` nulls a wide char's first half left of the cursor only before its loop:
    // with autowrap off, the cursor put back on the last column prints over the second half and
    // the first stays (a state the snapshot cannot write, so not a differential case). Expected
    // rows: `node apps/desktop/scripts/xterm-dump.mjs` on the same streams.
    use kaava_supervisor::engine::{Engine, canonical};
    let row = |cols: u16, stream: &str| {
        let mut e = Engine::new(cols, 2);
        e.feed(stream.as_bytes());
        canonical::dump(&e).lines().find(|l| l.starts_with("line ")).unwrap().to_string()
    };
    assert_eq!(
        row(8, "\x1b[?7lex日🚀日x"),
        "line 0 65|1|1|d|d||| 78|1|1|d|d||| 65e5|2|1|d|d||| |0|0|d|d||| 1f680|2|1|d|d||| |0|0|d|d||| 65e5|2|1|d|d||| 78|1|1|d|d|||"
    );
    // Through `Term::input` (not the ASCII run), after a wide char that did not fit.
    assert_eq!(row(6, "\x1b[?7lxxxx日日é"), "line 0 78|1|1|d|d|||*4 65e5|2|1|d|d||| e9|1|1|d|d|||");
}

/// Feeds `parts` in turn, each in 64 KiB pieces, returning the bytes the engine grew by and the
/// time it took.
fn feed_measured(e: &mut kaava_supervisor::engine::Engine, parts: &[&[u8]]) -> (usize, std::time::Duration) {
    let start = std::time::Instant::now();
    let grown = common::alloc::measure_growth(|| {
        for part in parts {
            part.chunks(64 * 1024).for_each(|c| e.feed(c));
        }
    });
    (grown, start.elapsed())
}

#[test]
fn p19_an_osc_past_xterms_payload_limit_does_nothing_and_holds_no_memory() {
    // xterm.js 6.0.0's `OscHandler` drops a payload (after `2;`) longer than 10 000 000 UTF-16
    // code units: `@xterm/headless` keeps a title of exactly 10 000 000 'a' or 5 000 000 U+1D400
    // (two units each), and with one unit more keeps the title it had.
    use kaava_supervisor::engine::Engine;
    let title = |payload: &str| {
        let mut e = Engine::new(10, 3);
        e.feed(b"\x1b]2;before\x07");
        let osc = format!("\x1b]2;{payload}\x07");
        osc.as_bytes().chunks(64 * 1024).for_each(|c| e.feed(c));
        e.term().title().map_or(0, |t| t.chars().map(char::len_utf16).sum::<usize>())
    };
    assert_eq!(title(&"a".repeat(10_000_000)), 10_000_000);
    assert_eq!(title(&"a".repeat(10_000_001)), 6, "one unit past the limit: dropped");
    assert_eq!(title(&"\u{1d400}".repeat(5_000_000)), 10_000_000);
    assert_eq!(title(&format!("{}a", "\u{1d400}".repeat(5_000_000))), 6, "counted in UTF-16 units");
    assert_eq!(title(&"x;".repeat(5_000_000)), 10_000_000, "a `;` in the payload counts");
    assert_eq!(title(&format!("{}y", "x;".repeat(5_000_000))), 6);

    // An unterminated 64 MiB OSC (upstream vte held all of it, 128 MiB with the Vec's doubling):
    // past the limit nothing more is kept, and the sequence ends without effect.
    let mut e = Engine::new(10, 3);
    e.feed(b"\x1b]2;before\x07");
    let junk = vec![b'z'; 64 << 20];
    let (grown, took) = feed_measured(&mut e, &[b"\x1b]2;", &junk]);
    assert!(grown < 1 << 20, "a 64 MiB OSC left {grown} bytes held");
    assert!(took.as_secs() < 60, "64 MiB of OSC took {took:?}");
    e.feed(b"\x07after");
    assert_eq!(e.term().title(), Some("before"));
    assert_eq!(e.term().grid()[Line(0)][Column(0)].c, 'a', "the parser is back in the ground state");

    // A long OSC that is dispatched leaves no buffer behind for the next one either.
    let mut e = Engine::new(10, 3);
    let long = format!("\x1b]2;{}\x07", "t".repeat(9_000_000));
    let (grown, _) = feed_measured(&mut e, &[long.as_bytes(), b"\x1b]2;short\x07"]);
    assert_eq!(e.term().title(), Some("short"));
    assert!(grown < 1 << 20, "after a 9 MB title and a short one, {grown} bytes are held");

    // OSC 8: a URI past the limit opens no link (the pen keeps the one it had).
    let mut e = Engine::new(10, 3);
    let osc8 = format!("\x1b]8;;http://e/1\x07a\x1b]8;;http://e/{}\x07b", "u".repeat(10_000_000));
    osc8.as_bytes().chunks(64 * 1024).for_each(|c| e.feed(c));
    let uri = |x: usize| e.term().grid()[Line(0)][Column(x)].hyperlink().map(|l| l.uri().to_string());
    assert_eq!(uri(0).as_deref(), Some("http://e/1"));
    assert_eq!(uri(1).as_deref(), Some("http://e/1"), "the long URI was dropped");
}

#[test]
fn p19_xterm_js_keeps_no_title_stack() {
    // Kaava's xterm.js allows no `windowOptions`, so it ignores `CSI 22 t` and `CSI 23 t` (vim
    // and neovim send them): the title is the last one set. Upstream alacritty pops it back, and
    // keeps up to 4 096 titles on its stack.
    use kaava_supervisor::engine::Engine;
    let mut e = Engine::new(10, 3);
    e.feed(b"\x1b]2;shell\x07\x1b[22;0t\x1b]2;vim\x07\x1b[23;0t");
    assert_eq!(e.term().title(), Some("vim"));
    e.feed(b"\x1b[22t\x1b]2;other\x07\x1b[23t");
    assert_eq!(e.term().title(), Some("other"));
    let title = format!("\x1b]2;{}\x07", "t".repeat(4096));
    let pushes = format!("{title}{}", "\x1b[22t".repeat(4096));
    let (grown, _) = feed_measured(&mut e, &[pushes.as_bytes()]);
    assert!(grown < 64 * 1024, "4 096 pushes of a 4 KiB title held {grown} bytes");
}

#[test]
fn p19_combining_marks_on_one_cell_cost_linear_time_and_memory() {
    // xterm.js appends a mark to its cell's combined string (`addCodepointToCell`); the engine
    // rebuilt the whole string for every mark, so marks on one cell were quadratic (8 M marks ran
    // past 10 minutes, under the sessions lock).
    use kaava_supervisor::engine::Engine;
    const MARKS: usize = 400_000;
    let mut e = Engine::new(10, 3);
    let stream = format!("e{}", "\u{301}".repeat(MARKS));
    let (grown, took) = feed_measured(&mut e, &[stream.as_bytes()]);
    let cell = &e.term().grid()[Line(0)][Column(0)];
    assert_eq!(cell.zerowidth().map(<[char]>::len), Some(MARKS));
    let entry = &e.term().grid()[Line(0)].combined()[0];
    assert_eq!((entry.0, entry.1.len(), entry.1[0]), (0, MARKS + 1, 'e'));
    // The cell's marks and the row's combined string: 4 bytes a char each, doubling.
    assert!(grown < MARKS * 4 * 2 * 2 + (1 << 20), "{MARKS} marks held {grown} bytes");
    assert!(took.as_secs() < 20, "{MARKS} marks on one cell took {took:?}");
}

/// A `Term` with Kaava's engine options (xterm.js semantics, its widths), and its parser.
fn xterm_term(cols: usize, rows: usize, history: usize) -> (Term<VoidListener>, Processor<NoSync>) {
    let cfg = Config { scrolling_history: history, xterm_js: true, char_width: kaava_supervisor::engine::width::char_width, ..Config::default() };
    (Term::new(cfg, &TermSize::new(cols, rows), VoidListener), Processor::new())
}

#[test]
fn p20_every_form_of_ed_3_and_ris_counts_as_a_scrollback_clear() {
    // xterm.js's `eraseInDisplay` reads `params.params[0]`: each of these is ED 3 there and clears
    // its scrollback (`trimStart`); so does RIS (new buffers). An embedder's history beyond the
    // `Term` (Kaava's cold rows) goes with it, so each must move the count, also with no history
    // left in the `Term` itself. Engine::feed matched only the literal `ESC [ 3 J`.
    let forms: [&[u8]; 6] = [b"\x1b[3J", b"\x1b[03J", b"\x1b[3;1J", b"\x1b[3:1J", "\u{9b}3J".as_bytes(), b"\x1bc"];
    for form in forms {
        let (mut t, mut p) = xterm_term(10, 3, 100);
        p.advance(&mut t, b"a\r\nb\r\nc\r\nd\r\n");
        let before = t.scrollback_clears();
        p.advance(&mut t, form);
        assert_eq!(t.scrollback_clears(), before + 1, "{form:?}");
        assert_eq!(t.grid().history_size(), 0, "{form:?}");
        // With nothing left in the `Term`'s own history, still a clear.
        p.advance(&mut t, form);
        assert_eq!(t.scrollback_clears(), before + 2, "{form:?} with no history");
    }
    // Not ED 0-2, nor ED 3 on the alternate screen (xterm.js clears that buffer's own).
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, b"\x1b[J\x1b[1J\x1b[2J\x1b[?1049h\x1b[3J\x1b[?1049l\x1b[3K\x1b[4J");
    assert_eq!(t.scrollback_clears(), 0);
}

#[test]
fn p20_ed_3_moves_the_saved_cursor_by_the_rows_above_too() {
    // The review's I7 at 80x3: `ESC[3;5H ESC7 ESC[H`, 1 200 lines, `ESC[3J ESC8 X`. xterm.js's
    // savedY is absolute and stays while ED 3 trims its whole scrollback, so the cursor comes back
    // to row 2 (`@xterm/headless` 6.0.0). Here the `Term` keeps 100 history rows and the rows above
    // them are an embedder's (handed over by `drain_history`, as Kaava's engine does).
    let lines: String = (0..1200).map(|n| format!("line {n}\r\n")).collect();
    let run = |rows_above: bool| {
        let (mut t, mut p) = xterm_term(80, 3, 2_000);
        p.advance(&mut t, b"\x1b[3;5H\x1b7\x1b[H");
        p.advance(&mut t, lines.as_bytes());
        let mut drained = 0;
        t.drain_history(100, |_, _| drained += 1);
        if rows_above {
            t.set_rows_above(drained);
        }
        p.advance(&mut t, b"\x1b[3J\x1b8X");
        (t.grid().cursor.point.line.0, t.grid().cursor.point.column.0, drained)
    };
    let (line, column, drained) = run(true);
    assert_eq!(drained, 1098);
    assert_eq!((line, column), (2, 5), "row 2 after the X, as xterm.js");
    assert_eq!(run(false).0, 0, "without the rows above, the saved line is moved by the 100 hot rows only");

    // ED 3 takes them: a second ED 3 moves the saved cursor no further.
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, b"\x1b7");
    t.set_rows_above(5);
    p.advance(&mut t, b"\x1b[3J");
    assert_eq!(t.grid().saved_cursor.point.line.0, 5);
    p.advance(&mut t, b"\x1b[3J");
    assert_eq!(t.grid().saved_cursor.point.line.0, 5);
    // xterm.js's `ybase` is at most its scrollback (10 000 lines).
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, b"\x1b7");
    t.set_rows_above(50_000);
    p.advance(&mut t, b"\x1b[3J");
    assert_eq!(t.grid().saved_cursor.point.line.0, 10_000);
    // Not on the alternate screen (its own history only), and not after RIS.
    let (mut t, mut p) = xterm_term(10, 3, 100);
    t.set_rows_above(7);
    p.advance(&mut t, b"\x1b[?1049h\x1b7\x1b[3J");
    assert_eq!(t.grid().saved_cursor.point.line.0, 0);
    p.advance(&mut t, b"\x1b[?1049l\x1bc\x1b7\x1b[3J");
    assert_eq!(t.grid().saved_cursor.point.line.0, 0, "RIS dropped the rows above");
    // An alternate screen with history of its own (an empty one keeps its length when the rows
    // shrink): ED 3 moves its saved cursor by that history alone.
    let (mut t, mut p) = xterm_term(10, 6, 100);
    t.xterm_resize(TermSize::new(10, 3), 10_000, false);
    p.advance(&mut t, b"\x1b[?1049h1\r\n2\r\n3\r\n4\r\n5\r\n6");
    let alt_history = t.grid().history_size() as i32;
    assert!(alt_history > 0);
    t.set_rows_above(7);
    p.advance(&mut t, b"\x1b7\x1b[3J");
    assert_eq!(t.grid().saved_cursor.point.line.0, 2 + alt_history, "saved on the last row");
}

#[test]
fn p21_decsed_3_clears_the_scrollback_and_protection_is_saved_with_the_cursor() {
    // xterm.js's DECSED is `eraseInDisplay` with `respectProtect`: its mode 3 trims the scrollback
    // as ED 3 does. DECSC saves `bg`, `BgFlags.PROTECTED` with it (differential streams pin the
    // erasing itself: `differential-found/decs*`).
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, b"a\r\nb\r\nc\r\nd\r\n\x1b[?3J");
    assert_eq!((t.scrollback_clears(), t.grid().history_size()), (1, 0));
    p.advance(&mut t, b"\x1b[1;1H\x1b[1\"q\x1b7\x1b[0\"qx\x1b8\x1b[Cy\x1b[?2K");
    let row = &t.grid()[Line(0)];
    assert_eq!((row[Column(0)].c, row[Column(1)].c), (' ', 'y'), "x was not protected, y was (DECRC)");
    assert!(row[Column(1)].flags.contains(Flags::PROTECTED));
}

#[test]
fn p22_x10_mouse_is_one_of_xterms_protocols() {
    use alacritty_terminal::term::TermMode;
    let (mut t, mut p) = xterm_term(10, 3, 0);
    p.advance(&mut t, b"\x1b[?1000h\x1b[?9h");
    assert!(t.mode().contains(TermMode::MOUSE_X10) && !t.mode().contains(TermMode::MOUSE_REPORT_CLICK), "?9 replaces ?1000");
    p.advance(&mut t, b"\x1b[?1002h");
    assert!(!t.mode().contains(TermMode::MOUSE_X10) && t.mode().contains(TermMode::MOUSE_DRAG));
    for reset in [&b"\x1b[?9l"[..], b"\x1b[?1000l", b"\x1b[?1003l"] {
        p.advance(&mut t, b"\x1b[?9h");
        p.advance(&mut t, reset);
        assert!(!t.mode().intersects(TermMode::MOUSE_MODE), "{reset:?} ends X10 tracking");
    }
}

#[test]
fn p22_the_alternate_grid_and_each_buffers_tab_stops_are_readable() {
    let (mut t, mut p) = xterm_term(20, 3, 0);
    // xterm.js keeps the alternate buffer's savedX / savedY across `?1049l`.
    p.advance(&mut t, b"\x1b[?1049h\x1b[2;3H\x1b7\x1b[?1049l");
    assert_eq!((t.alt_grid().saved_cursor.point.line.0, t.alt_grid().saved_cursor.point.column.0), (1, 2));
    assert!(std::ptr::eq(t.main_grid(), t.grid()));
    // Tab stops per buffer: the main one's set by TBC + HTS, the alternate one's the defaults.
    p.advance(&mut t, b"\x1b[3g\x1b[5G\x1bH");
    let stops = |s: &[bool]| s.iter().enumerate().filter(|e| *e.1).map(|e| e.0).collect::<Vec<_>>();
    assert_eq!((stops(t.tab_stops().0), stops(t.tab_stops().1)), (vec![4], vec![0, 8, 16]));
    p.advance(&mut t, b"\x1b[?1049h\x1b[3G\x1bH");
    assert!(std::ptr::eq(t.alt_grid(), t.grid()));
    assert_eq!((stops(t.tab_stops().0), stops(t.tab_stops().1)), (vec![4], vec![0, 2, 8, 16]), "(main, alternate) on the alternate screen too");
}

#[test]
fn p22_every_charset_has_its_designation() {
    use alacritty_terminal::vte::ansi::StandardCharset;
    for byte in 0x20u8..0x7f {
        if let Some(set) = StandardCharset::from_designation(byte) {
            assert_eq!(StandardCharset::from_designation(set.designation()), Some(set), "{}", byte as char);
        }
    }
    let finals: Vec<u8> = (0x20u8..0x7f).filter(|&b| StandardCharset::from_designation(b).is_some()).collect();
    assert_eq!(finals, b"04567=ABCEHKQRYZ".to_vec(), "xterm.js 6.0.0's CHARSETS keys");
}

/// Kaava P18's cases (the review's table, from xterm.js 6.0.0's `Utf8ToUtf32`): each stream and
/// the text `@xterm/headless` shows for it on the first row (the differential stream
/// `differential-found/invalid-utf8-is-dropped-24x8.bin` holds them all against the reference).
const P18_CASES: &[(&[u8], &str)] = &[
    // Stray continuation bytes and F8-FF: dropped.
    (b"a\x80b\xbfc\xf8d\xffe", "abcde"),
    // A C0 / C1 lead and its continuation: both dropped.
    (b"a\xc0\x80b\xc1\xbfc", "abc"),
    // Truncated: the lead and the continuations so far dropped, the next byte read normally.
    (b"a\xe2\x82b\xe2c\xf0\x9f\x98d\xc3e", "abcde"),
    // A 3-byte overlong, a surrogate, U+FEFF: all 3 bytes dropped.
    (b"a\xe0\x80\x80b\xed\xa0\x80c\xef\xbb\xbfd", "abcd"),
    // A 4-byte sequence below U+10000 or above U+10FFFF (F5-F7 leads too): all 4 dropped.
    (b"a\xf0\x80\x80\x80b\xf4\x90\x80\x80c\xf5\x80\x80\x80d\xf7\xbf\xbf\xbfe", "abcde"),
    // A lone 0x85 is not NEL, nor 0x9B a CSI (upstream executed them as C1 controls).
    (b"a\x85b\x9b31mc", "ab31mc"),
    // Valid text around them is untouched: a 2-, 3- and 4-byte character, a UTF-8 C1 control.
    (b"\xc3\xa9\xff\xe2\x80\x94\x80\xf0\x9f\x9a\x80", "é—🚀"),
];

fn first_row(e: &kaava_supervisor::engine::Engine) -> String {
    let row = &e.term().grid()[Line(0)];
    let mut s = String::new();
    for x in 0..row.len() {
        let cell = &row[Column(x)];
        if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            s.push(cell.c);
        }
    }
    s.trim_end().to_string()
}

#[test]
fn p18_invalid_utf8_and_bom_are_dropped_as_xterm_js_drops_them() {
    use kaava_supervisor::engine::Engine;
    for &(stream, want) in P18_CASES {
        let whole = {
            let mut e = Engine::new(24, 3);
            e.feed(stream);
            assert_eq!(first_row(&e), want, "{stream:?}");
            state(&e)
        };
        // Wherever the stream is cut (xterm.js's own decoder loses a character cut after a 0x80
        // continuation byte, `E2 80 | 94`; the engine does not reproduce that).
        for at in 1..stream.len() {
            let mut e = Engine::new(24, 3);
            e.feed(&stream[..at]);
            e.feed(&stream[at..]);
            assert!(state(&e) == whole, "{stream:?} cut at {at}");
        }
        for at in 1..stream.len() {
            for at2 in at + 1..stream.len() {
                let mut e = Engine::new(24, 3);
                e.feed(&stream[..at]);
                e.feed(&stream[at..at2]);
                e.feed(&stream[at2..]);
                assert!(state(&e) == whole, "{stream:?} cut at {at} and {at2}");
            }
        }
    }
    // U+FEFF is dropped (the cursor stays at 5), also cut between feeds and inside an OSC.
    let mut e = Engine::new(10, 2);
    e.feed(b"\xef\xbb\xbfhello\x1b]2;t\xef\xbb");
    e.feed(b"\xbfi\xfftle\x07");
    assert_eq!((first_row(&e).as_str(), e.cursor_report(), e.term().title()), ("hello", (1, 6), Some("title")));
    // A sequence cut by the end of a feed and then by ESC: dropped, the ESC read.
    let mut e = Engine::new(10, 2);
    e.feed(b"a\xe2\x82");
    e.feed(b"\x1b[31mb");
    assert_eq!(first_row(&e), "ab");
    assert_ne!(e.term().grid()[Line(0)][Column(1)].fg, e.term().grid()[Line(0)][Column(0)].fg, "the SGR after it applies");
}

#[test]
fn p23_a_zero_width_char_at_a_pending_wrap_puts_xterms_x_at_cols_plus_one() {
    // `@xterm/headless` 6.0.0 at 10x3: `abcdefghij`, SGR (the mark then joins nothing), U+0301:
    // `x` is 11 (CPR 12); DECSC saves it; ED / EL bring it to 10; LF to 10 on the next row; a
    // second mark wraps.
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, "abcdefghij\x1b[m\u{301}".as_bytes());
    assert_eq!(t.xterm_cursor_x(), 11);
    p.advance(&mut t, b"\x1b[31m\x1b7");
    assert_eq!((t.xterm_cursor_x(), t.xterm_saved_overflow()), (11, [true, false]), "SGR keeps it, DECSC saves it");
    p.advance(&mut t, b"\x1b[K");
    assert_eq!(t.xterm_cursor_x(), 10, "EL: _restrictCursor(cols)");
    p.advance(&mut t, "\x1b[m\u{301}\n".as_bytes());
    assert_eq!((t.xterm_cursor_x(), t.grid().cursor.point.line.0), (10, 1), "LF: x-- from cols + 1");
    // A second mark wraps and takes a cell on the next row.
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, "abcdefghij\x1b[m\u{301}\u{301}".as_bytes());
    assert_eq!((t.grid().cursor.point.line.0, t.xterm_cursor_x()), (1, 1));
    assert!(t.grid()[Line(1)].wrapped() && t.grid()[Line(1)][Column(0)].flags.contains(Flags::ZERO_WIDTH));
    // Any other print wraps from cols + 1 as from cols; a resize, RIS and DECSTR clear it.
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, "abcdefghij\x1b[m\u{301}\x1b7x".as_bytes());
    assert_eq!((t.grid().cursor.point.line.0, t.xterm_cursor_x()), (1, 1));
    assert_eq!(t.xterm_saved_overflow(), [true, false]);
    t.xterm_resize(TermSize::new(12, 3), 10_000, false);
    assert_eq!(t.xterm_saved_overflow(), [false, false]);
    p.advance(&mut t, "\x1b[1;12Hx\x1b[m\u{301}\x1b7\x1b[!p".as_bytes());
    assert_eq!((t.xterm_cursor_x(), t.xterm_saved_overflow()), (13, [false, false]), "DECSTR: savedX = 0");
    p.advance(&mut t, b"\x1bc");
    assert_eq!(t.xterm_cursor_x(), 0);
    // On a one-row screen the cursor comes back to the same pending wrap after a print: that
    // print ended the overflow, so the next mark overflows again rather than wrapping.
    let (mut t, mut p) = xterm_term(10, 1, 100);
    p.advance(&mut t, "abcdefghij\x1b[m\u{301}0123456789\x1b[m\u{301}".as_bytes());
    assert_eq!(t.xterm_cursor_x(), 11);
    // And back at the point of an overflow by a cursor move: the print there ended it too.
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, "abcdefghij\x1b[m\u{301}é\x1b[1;10Hé\x1b[m\u{301}".as_bytes());
    assert_eq!((t.grid().cursor.point.line.0, t.xterm_cursor_x()), (0, 11), "a print outside the ASCII runs");
}

#[test]
fn p23_the_main_scroll_region_is_readable_under_the_alternate_screen() {
    let (mut t, mut p) = xterm_term(10, 6, 0);
    p.advance(&mut t, b"\x1b[2;4r\x1b[?1049h\x1b[3;5r");
    assert_eq!((t.main_scroll_region(), t.scroll_region()), (Line(1)..Line(4), Line(2)..Line(5)));
    p.advance(&mut t, b"\x1b[?1049l");
    assert_eq!((t.main_scroll_region(), t.scroll_region()), (Line(1)..Line(4), Line(1)..Line(4)));
}

#[test]
fn p24_drained_history_rows_are_kept_for_the_next_lines_then_freed_at_rest() {
    // A flood scrolls rows into the history and the engine drains them to the cold part, step
    // after step: the rows a drain drops are the ones the next step's lines need. They stay
    // cached as many as the history grew by since the last drain, and a drain with no growth
    // since gives them back (at rest a session keeps no more than before).
    let (mut t, mut p) = xterm_term(120, 30, 5_000);
    let lines = "y\r\n".repeat(600);
    p.advance(&mut t, lines.as_bytes());
    let row = 120 * std::mem::size_of::<Cell>();
    let freed = |t: &mut Term<VoidListener>| {
        let before = common::alloc::live();
        t.drain_history(0, |_, _| {});
        (before - common::alloc::live()) as i64
    };
    assert!(freed(&mut t) < 100 * row as i64, "the 600 drained rows stay cached");
    // The next 600 lines take them: nothing new is allocated for their rows.
    let grown = common::alloc::measure_growth(|| p.advance(&mut t, lines.as_bytes()));
    assert!(grown < 100 * row, "600 more lines allocated {grown} bytes");
    // Drained again, then once more with nothing new: the cache goes back to 64 rows.
    freed(&mut t);
    let at_rest = freed(&mut t);
    assert!(at_rest > 500 * row as i64, "an idle drain freed only {at_rest} bytes");
}

#[test]
fn p24_an_erase_to_the_end_writes_only_the_used_cells() {
    // `line ESC[K` at 120 columns: the erase leaves the row's `occ` at the text, so its next
    // reset clears 4 cells, not 120 (P10's invariant holds: the cells past it are the fill).
    let (mut t, mut p) = xterm_term(120, 3, 100);
    p.advance(&mut t, b"line\x1b[K");
    assert_eq!(t.grid()[Line(0)].occ(), 4);
    p.advance(&mut t, b"\r\n\x1b[44mab\x1b[K");
    let row = &t.grid()[Line(1)];
    assert_eq!(row.occ(), 120, "another background: every cell written");
    check_occ(t.grid(), "after the erases");
}

#[test]
#[ignore = "release: cargo test --release --test vendored_engine -- --ignored short_line_floods"]
fn p24_short_line_floods_feed_fast_enough() {
    // The review's I9: per scrolled row the engine cost about 0.22 us (a `yes` flood a third of a
    // core). Engine::feed at 120x30, in 64 KiB chunks (what the session's coalescer hands it in
    // a flood, `COALESCE_MAX`) and in 4 KiB ones. Floors well under what this machine measures
    // after P24 and over what it measured before (64 KiB: LF 2.6, CRLF 6.9, `y` 10.6,
    // `line ESC[K` 18.9 MiB/s).
    use kaava_supervisor::engine::Engine;
    let cases: [(&str, &[u8], f64); 4] = [("LF", b"\n", 8.0), ("CRLF", b"\r\n", 20.0), ("yes", b"y\r\n", 20.0), ("line EL", b"line\x1b[K\r\n", 30.0)];
    let mut slow = Vec::new();
    for (name, unit, floor) in cases {
        let data = unit.repeat((16 << 20) / unit.len());
        for chunk in [65_536, 4_096] {
            let mut e = Engine::new(120, 30);
            data.chunks(chunk).take((1 << 20) / chunk).for_each(|c| e.feed(c));
            let start = std::time::Instant::now();
            data.chunks(chunk).for_each(|c| e.feed(c));
            let rate = data.len() as f64 / start.elapsed().as_secs_f64() / 1048576.0;
            println!("{name}, {} KiB chunks: {rate:.1} MiB/s", chunk / 1024);
            if chunk == 65_536 && rate <= floor {
                slow.push(format!("{name}: {rate:.1} MiB/s, floor {floor}"));
            }
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}

#[test]
fn p25_decaln_drops_the_rows_combined_strings() {
    // xterm.js's `screenAlignmentPattern` fills each row with `BufferLine.fill`, which empties
    // its `_combined` map: no entry is left for a reflow's `copyCellsFrom` to carry onto a cell
    // with marks later (the cells' own fill is held to xterm.js by the differential streams
    // `decaln-*` and the reflow scenario `decaln_fills_the_alternate_screens_whole_rows`).
    let (mut t, mut p) = xterm_term(10, 3, 100);
    p.advance(&mut t, "e\u{301}xa\u{308}".as_bytes());
    assert_eq!(t.grid()[Line(0)].combined().len(), 2);
    p.advance(&mut t, b"\x1b#8");
    assert!(t.grid()[Line(0)].combined().is_empty(), "{:?}", t.grid()[Line(0)].combined());
    assert_eq!(t.grid()[Line(0)][Column(0)].c, 'E');
}

#[test]
fn p27_a_parser_is_at_rest_only_between_characters_and_sequences() {
    let (mut t, mut p) = xterm_term(20, 5, 100);
    assert!(p.is_ground());
    for (bytes, rest) in [
        (&b"\x1b"[..], false),
        (b"[3", false),
        (b"1mx", true),
        (b"\xe2\x9c", false),
        (b"\x93", true),
        (b"\x1b]0;title", false),
        (b"\x07", true),
        (b"\xc2", false),
        (b"\x9b", false),
        (b"2Jz", true),
        (b"\x1bP1$r", false),
        (b"\x1b\\", true),
    ] {
        p.advance(&mut t, bytes);
        assert_eq!(p.is_ground(), rest, "after {:?}", String::from_utf8_lossy(bytes));
    }
}

#[test]
fn p27_plain_lines_can_be_skipped_only_where_their_effect_is_known() {
    for (setup, can) in [
        (&b""[..], true),
        (b"x\r\n", true),
        (b"x", false),
        (b"\x1b[1;20Hx\r", true),
        (b"\x1b[1;20Hx", false),
        (b"\x1b[?1049h", false),
        (b"\x1b[2;4r", false),
        (b"\x1b[2;4r\x1b[r", true),
        (b"\x1b[1;4r", false),
        (b"\x1b]8;;https://a.example/\x1b\\", false),
        (b"\x1b]8;;https://a.example/\x1b\\x\x1b]8;;\x1b\\\r\n", false),
        (b"\x1b[31;1;4:3m\r\n", true),
    ] {
        let (mut t, mut p) = xterm_term(20, 5, 100);
        p.advance(&mut t, setup);
        assert_eq!(t.can_skip_plain_lines(), can, "{:?}", String::from_utf8_lossy(setup));
    }
    // Upstream's semantics: never.
    let (t, _) = term(100);
    assert!(!t.can_skip_plain_lines());
}

#[test]
fn p27_skipped_plain_lines_move_the_cursor_and_the_saved_cursor_as_parsed_ones() {
    // From the top, the middle and the bottom row, fewer lines than the rows below, as many, and
    // more: the cursor, the saved cursor (it follows the lines into the history, P7), the wrap
    // flags of the rows the cursor goes onto, and what a DECRC and a CPR-like read give after.
    for start in [1, 3, 5] {
        for n in [0, 1, 2, 4, 5, 9, 40] {
            let setup = format!("\x1b[2;3H\x1b7{}\x1b[{start};1H", "w".repeat(45));
            let (mut a, mut pa) = xterm_term(10, 5, 1_000);
            let (mut b, mut pb) = xterm_term(10, 5, 1_000);
            pa.advance(&mut a, setup.as_bytes());
            pb.advance(&mut b, setup.as_bytes());
            assert!(a.can_skip_plain_lines());
            pa.advance(&mut a, &b"line\r\n".repeat(n));
            b.skip_plain_lines(n);
            let what = format!("from row {start}, {n} lines");
            assert_eq!(a.grid().cursor.point, b.grid().cursor.point, "{what}");
            assert_eq!(a.grid().saved_cursor.point, b.grid().saved_cursor.point, "{what}");
            assert_eq!(a.xterm_cursor_x(), b.xterm_cursor_x(), "{what}");
            let rows_moved_onto = (start..5).take(n);
            for y in rows_moved_onto {
                assert!(!b.grid()[Line(y)].wrapped(), "{what}: row {y} still wrapped");
            }
            assert!(b.can_skip_plain_lines(), "{what}");
            for t in [(&mut a, &mut pa), (&mut b, &mut pb)] {
                t.1.advance(t.0, b"\x1b8X");
            }
            assert_eq!(a.grid().cursor.point, b.grid().cursor.point, "{what}: after DECRC");
        }
    }
}

#[test]
#[ignore = "release: cargo test --release --test vendored_engine -- --ignored short_line_floods"]
fn p27_short_line_floods_held_back_cost_a_scan() {
    // G1 (c) of the plan: `yes` through ConPTY cost the supervisor a third of a core (about
    // 40 MiB/s through `Engine::feed`), G1 (b) the loadgen flood (`flood-tail.bin`) about 3 % of
    // one (about 150 MiB/s). As a session feeds them (`Engine::feed_deferred`, in the coalescer's
    // 16 and 64 KiB pieces, settled at the end as a snapshot would), plain lines are held and the
    // oldest dropped unparsed. The floor fails on the engine that parses every line.
    use kaava_supervisor::engine::Engine;
    let flood = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/vt/flood-tail.bin")).unwrap();
    // The flood's lines from its first line feed on (its start sets modes); 16 MiB of them.
    let start = flood.windows(2).position(|w| w == b"\r\n").unwrap() + 2;
    let flood = flood[start..].repeat((16 << 20) / (flood.len() - start) + 1);
    let cases: [(&str, Vec<u8>, f64); 3] =
        [("yes", b"y\r\n".repeat((16 << 20) / 3), 400.0), ("hello world", b"hello world\r\n".repeat((16 << 20) / 13), 400.0), ("loadgen flood", flood, 400.0)];
    let mut slow = Vec::new();
    for (name, data, floor) in &cases {
        for chunk in [65_536, 16_384] {
            let (mut best, mut settle) = (f64::MAX, f64::MAX);
            let mut dropped = 0;
            for _ in 0..3 {
                let mut e = Engine::new(120, 30);
                e.feed(b"$ yes\r\n");
                let start = std::time::Instant::now();
                data.chunks(chunk).for_each(|c| e.feed_deferred(c));
                let settling = std::time::Instant::now();
                e.settle();
                settle = settle.min(settling.elapsed().as_secs_f64());
                best = best.min(start.elapsed().as_secs_f64());
                dropped = e.lines_dropped();
            }
            let rate = data.len() as f64 / best / 1048576.0;
            // The settle is what a snapshot of such a tab adds under the lock.
            println!("{name}, {} KiB chunks, held: {rate:.1} MiB/s ({dropped} lines dropped; the settle at the end {:.2} ms)", chunk / 1024, settle * 1e3);
            if rate <= *floor {
                slow.push(format!("{name} in {chunk}: {rate:.1} MiB/s, floor {floor}"));
            }
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}

#[test]
fn p28_the_saved_cursor_line_stops_far_above_the_screen() {
    // The saved cursor follows the lines into the history (P7) one row a scroll, as an `i32`:
    // after 2^31 scrolls it overflowed (a panic in debug builds; in release DECRC then went to
    // the bottom row, not the top). Skipped plain lines (P27) and parsed ones both stop at a
    // floor far above anything a scrollback holds, and DECRC still clamps to the first row.
    let (mut t, mut p) = xterm_term(80, 24, 1_000);
    p.advance(&mut t, b"\x1b[H\x1b7");
    t.skip_plain_lines((1 << 31) - 100);
    t.skip_plain_lines(1 << 31);
    p.advance(&mut t, &b"y\r\n".repeat(200));
    let floor = t.grid().saved_cursor.point.line.0;
    assert!((i32::MIN / 2..-(1 << 29)).contains(&floor), "saved line {floor}");
    p.advance(&mut t, b"\x1b8");
    assert_eq!(t.grid().cursor.point.line, Line(0), "DECRC from far above the screen");
    // Parsed lines alone, from just above the floor.
    let (mut t, mut p) = xterm_term(80, 24, 1_000);
    p.advance(&mut t, b"\x1b[H\x1b7");
    t.skip_plain_lines((i32::MAX / 2) as usize + 10);
    p.advance(&mut t, &b"y\r\n".repeat(100));
    assert_eq!(t.grid().saved_cursor.point.line.0, i32::MIN / 2);
}
