//! The engine's state as canonical text: exactly the format `apps/desktop/scripts/xterm-dump.mjs`
//! prints for a reference xterm.js, so the two compare line by line (the fidelity harness,
//! `kaava-engine-dump`, `tests/snapshot_fixtures.rs`). A test tool: nothing in a session uses it.
//!
//! The lines are the engine's own (the hot history and the screen of the active grid; the cold
//! history is text, compared through a snapshot instead), oldest first.
use std::fmt::Write as _;

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{
        TermMode,
        cell::{Cell, Flags},
    },
    vte::ansi::{CharsetIndex, Color, CursorShape, StandardCharset},
};

use super::{Engine, Silent};

/// The engine's terminal.
type Term = alacritty_terminal::term::Term<Silent>;

/// `%<hex>;` for anything but printable ASCII, and for `%`, `|` and `*` (the dump's separators).
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if ('\x21'..='\x7e').contains(&c) && !"%|*".contains(c) {
            out.push(c);
        } else {
            let _ = write!(out, "%{:x};", c as u32);
        }
    }
    out
}

fn color(c: Color) -> String {
    match c {
        Color::Named(n) if (n as usize) < 16 => format!("p{}", n as usize),
        Color::Named(_) => "d".into(),
        Color::Indexed(i) => format!("p{i}"),
        Color::Spec(rgb) => format!("r{:02x}{:02x}{:02x}", rgb.r, rgb.g, rgb.b),
    }
}

fn cell(term: &Term, c: &Cell) -> String {
    // `WRITTEN` is xterm.js's content (a spacer has none).
    let written = c.flags.contains(Flags::WRITTEN);
    let mut chars = Vec::new();
    if written {
        chars.push(if c.c == '\t' { ' ' } else { c.c });
    }
    chars.extend(c.zerowidth().unwrap_or_default());
    let chars: Vec<String> = chars.iter().map(|c| format!("{:x}", *c as u32)).collect();
    let width = if c.flags.contains(Flags::WIDE_CHAR) {
        2
    } else if c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::ZERO_WIDTH) {
        0
    } else {
        1
    };
    format!("{}|{width}|{}|{}", chars.join("+"), u8::from(written), attrs(term, c))
}

/// `fg|bg|flags|ulc|link` of a cell, or of a cursor's pen (its template cell). A link whose data
/// xterm.js dropped (P13, `Term::link_alive`) is `?`, as the reference dump prints it.
fn attrs(term: &Term, c: &Cell) -> String {
    let mut flags = String::new();
    let underline = [
        (Flags::UNDERLINE, "u1"),
        (Flags::DOUBLE_UNDERLINE, "u2"),
        (Flags::UNDERCURL, "u3"),
        (Flags::DOTTED_UNDERLINE, "u4"),
        (Flags::DASHED_UNDERLINE, "u5"),
    ]
    .into_iter()
    .find(|(f, _)| c.flags.contains(*f));
    for (flag, letter) in [(Flags::BOLD, "b"), (Flags::DIM, "d"), (Flags::ITALIC, "i")] {
        if c.flags.contains(flag) {
            flags.push_str(letter);
        }
    }
    if let Some((_, u)) = underline {
        flags.push_str(u);
    }
    for (flag, letter) in [(Flags::BLINK, "k"), (Flags::INVERSE, "v"), (Flags::HIDDEN, "h"), (Flags::STRIKEOUT, "s"), (Flags::OVERLINE, "o")] {
        if c.flags.contains(flag) {
            flags.push_str(letter);
        }
    }
    let ulc = match (underline, c.underline_color()) {
        (Some(_), Some(u)) => color(u),
        _ => String::new(),
    };
    let link = c.hyperlink().map(|l| if term.link_alive(&l) { escape(l.uri()) } else { "?".into() }).unwrap_or_default();
    format!("{}|{}|{flags}|{ulc}|{link}", color(c.fg), color(c.bg))
}

/// Cells as `cell cell*3 cell`.
fn runs(cells: &[String], out: &mut String) {
    let mut i = 0;
    while i < cells.len() {
        let mut n = 1;
        while i + n < cells.len() && cells[i + n] == cells[i] {
            n += 1;
        }
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&cells[i]);
        if n > 1 {
            let _ = write!(out, "*{n}");
        }
        i += n;
    }
}

/// The canonical text of `e`'s state.
pub fn dump(e: &Engine) -> String {
    let term = e.term();
    let grid = term.grid();
    let mode = *term.mode();
    let alt = mode.contains(TermMode::ALT_SCREEN);
    let (cols, rows) = (grid.columns(), grid.screen_lines());
    let mut out = format!("size {cols} {rows}\n");
    let oldest = -(grid.history_size() as i32);
    for y in oldest..rows as i32 {
        // xterm.js's `isWrapped`: this row continues the one above (P7 keeps it on the row).
        let row = &grid[Line(y)];
        let wrapped = row.wrapped();
        let cells: Vec<String> = (0..cols).map(|x| cell(term, &row[Column(x)])).collect();
        let _ = write!(out, "line {} ", u8::from(wrapped));
        runs(&cells, &mut out);
        out.push('\n');
    }
    let cursor = &grid.cursor;
    // With the pen each one writes with.
    // xterm.js's `x` (P23: `cols + 1` after a zero-width char at a pending wrap).
    let _ = writeln!(out, "cursor {} {} {}", term.xterm_cursor_x(), cursor.point.line.0, attrs(term, &cursor.template));
    let saved = &grid.saved_cursor;
    // xterm.js's `savedY` is absolute; relative to the screen it may be above it (then DECRC goes
    // to the first row, and the reference dump prints 0) or below it.
    let overflow = usize::from(term.xterm_saved_overflow()[usize::from(alt)]);
    let _ = writeln!(out, "saved {} {} {}", saved.point.column.0 + usize::from(saved.input_needs_wrap) + overflow, saved.point.line.0.max(0), attrs(term, &saved.template));
    let region = term.scroll_region();
    let _ = writeln!(out, "region {} {}", region.start.0, region.end.0 - 1);
    let on = |m: TermMode| u8::from(mode.contains(m));
    let mouse = if mode.contains(TermMode::MOUSE_X10) {
        "x10"
    } else if mode.contains(TermMode::MOUSE_MOTION) {
        "any"
    } else if mode.contains(TermMode::MOUSE_DRAG) {
        "drag"
    } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
        "vt200"
    } else {
        "none"
    };
    let _ = writeln!(
        out,
        "modes appCursor={} appKeypad={} bracketedPaste={} focus={} insert={} lnm={} mouse={mouse} mouseEncoding={} origin={} reverseWrap={} wrap={}",
        on(TermMode::APP_CURSOR),
        on(TermMode::APP_KEYPAD),
        on(TermMode::BRACKETED_PASTE),
        on(TermMode::FOCUS_IN_OUT),
        on(TermMode::INSERT),
        on(TermMode::LINE_FEED_NEW_LINE),
        if mode.contains(TermMode::SGR_MOUSE) { "SGR" } else { "DEFAULT" },
        on(TermMode::ORIGIN),
        u8::from(term.reverse_wraparound()),
        on(TermMode::LINE_WRAP),
    );
    let set = |g: CharsetIndex| match cursor.charsets[g] {
        StandardCharset::Ascii => 'B',
        StandardCharset::SpecialCharacterAndLineDrawing => '0',
        // As xterm-dump.mjs prints them: it tells the DEC graphics set apart from the others only
        // (its probe is `q`), so a national set is `B` in both dumps.
        _ => 'B',
    };
    let _ = writeln!(out, "charsets g{} {}{}", term.active_charset() as usize, set(CharsetIndex::G0), set(CharsetIndex::G1));
    match term.cursor_style_set() {
        Some(style) => {
            let shape = match style.shape {
                CursorShape::Underline => "underline",
                CursorShape::Beam => "bar",
                _ => "block",
            };
            let _ = writeln!(out, "cursorStyle {shape} {}", u8::from(style.blinking));
        }
        None => out.push_str("cursorStyle - -\n"),
    }
    let _ = writeln!(out, "cursorVisible {}", on(TermMode::SHOW_CURSOR));
    let _ = writeln!(out, "buffer {}", if alt { "alternate" } else { "normal" });
    let _ = writeln!(out, "title {}", escape(term.title().unwrap_or("")));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_is_the_reference_dumps() {
        // `node scripts/xterm-dump.mjs` on the same stream, at 20x3, printed exactly this.
        let mut e = Engine::new(20, 3);
        e.feed("ab  c\x1b[31mred\x1b[4:3mcurl\x1b]8;;http://x|y\x1b\\L\x1b]8;;\x1b\\\r\n\x1b[44m\x1b[K\x1b[0m日e\u{301}\x1b]2;té\x07".as_bytes());
        let want = "size 20 3
line 0 61|1|1|d|d||| 62|1|1|d|d||| 20|1|1|d|d|||*2 63|1|1|d|d||| 72|1|1|p1|d||| 65|1|1|p1|d||| 64|1|1|p1|d||| 63|1|1|p1|d|u3|| 75|1|1|p1|d|u3|| 72|1|1|p1|d|u3|| 6c|1|1|p1|d|u3|| 4c|1|1|p1|d|u3||http://x%7c;y |1|0|d|d|||*7
line 0 65e5|2|1|d|d||| |0|0|d|d||| 65+301|1|1|d|d||| |1|0|d|p4|||*17
line 0 |1|0|d|d|||*20
cursor 3 1 d|d|||
saved 0 0 d|d|||
region 0 2
modes appCursor=0 appKeypad=0 bracketedPaste=0 focus=0 insert=0 lnm=0 mouse=none mouseEncoding=DEFAULT origin=0 reverseWrap=0 wrap=1
charsets g0 BB
cursorStyle - -
cursorVisible 1
buffer normal
title t%e9;
";
        assert_eq!(dump(&e), want);
    }
}
