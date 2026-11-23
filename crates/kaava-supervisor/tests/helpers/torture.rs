//! Writes a stream exercising what a snapshot must carry (the fidelity fixture `torture`,
//! `tests/capture_fixtures.rs`): every SGR attribute, 16/256/truecolor, underline styles and colour,
//! CJK, emoji, VS16, ZWJ, flags, combining marks, OSC 8, a title, DEC line drawing, 320-column
//! wrapped lines, an Ink-like 6-line redraw under `?2026`, kitty push, a scroll region, `?25l`, the
//! mouse and focus modes, bracketed paste, application cursor and keypad, DECSCUSR, chars whose
//! width only xterm.js's table gets right, and a saved cursor with a pen.
//!
//! `kaava-test-torture [ink-frames]` (default 200).
use std::{io::Write, thread::sleep, time::Duration};

fn main() {
    let frames: usize = std::env::args().nth(1).map(|s| s.parse().expect("ink-frames")).unwrap_or(200);
    let mut o = std::io::stdout().lock();
    let mut w = |s: &str| {
        o.write_all(s.as_bytes()).unwrap();
        o.flush().unwrap();
    };
    w("\x1b]0;Kaava torture ✓\x07");
    w("\x1b[?2004h\x1b[?1004h\x1b[?1000h\x1b[?1006h\x1b[?1h\x1b=\x1b[5 q");
    for n in 0..60 {
        w(&format!(
            "line {n:03} \x1b[1mbold\x1b[22m \x1b[2mdim\x1b[22m \x1b[3mital\x1b[23m \x1b[4mul\x1b[24m \x1b[4:3mcurly\x1b[4:0m \x1b[21mdbl\x1b[24m \x1b[5mblink\x1b[25m \x1b[7minv\x1b[27m \x1b[8mhid\x1b[28m \x1b[9mstrike\x1b[29m \x1b[53mover\x1b[55m\r\n"
        ));
        w(&format!(
            "\x1b[3{}m16c\x1b[9{}mbright\x1b[38;5;{}m256\x1b[38;2;{};{};{}mtrue\x1b[48;2;20;40;{}mbg\x1b[58;2;255;0;0m\x1b[4mulc\x1b[0m 日本語テキスト 🚀✅ ✓✗ ❤️ e\u{301} a\u{308} 한국어 ─│┌┐ 👨\u{200d}👩\u{200d}👧 🇯🇵 \x1b]8;;https://example.com/{n}\x1b\x5clink{n}\x1b]8;;\x1b\x5c\r\n",
            n % 8,
            n % 8,
            n * 4 % 256,
            n * 4,
            255 - n * 4,
            128,
            n * 4
        ));
        if n % 10 == 0 {
            w(&format!("{}\r\n", "wrap-me-".repeat(40)));
            w("\x1b(0lqqqqk\x1b(B box\r\n");
        }
    }
    // An Ink-like redraw: a region of 6 lines redrawn by moving up, inside synchronized output.
    w("\x1b[>5u");
    w(&"\r\n".repeat(6));
    for f in 0..frames {
        w("\x1b[?2026h\x1b[6A\r");
        for l in 0..6 {
            w(&format!("\x1b[2K\x1b[38;2;214;178;94m{}\x1b[0m │ frame {f:05} row {l} {}\x1b[K\r\n", ['⠋', '⠙', '⠹', '⠸'][f % 4], "·".repeat((f + l) % 40)));
        }
        w("\x1b[?2026l");
        sleep(Duration::from_millis(5));
    }
    // Codepoints whose width unicode-width gets differently from xterm.js's unicode11 (P3): 🫠
    // (Unicode 14), a soft hyphen, the Yijing trigram ☰.
    w("\x1b[20;1Hwidths: \u{1FAE0}|\u{AD}|\u{2630}|end\r\n");
    w("\x1b[3;18r\x1b[18;1Hin scroll region A\r\nin scroll region B\r\n\x1b[r");
    // A saved cursor with a pen (DECSC), left saved.
    w("\x1b[5;9H\x1b[1;35m\x1b7\x1b[0m");
    w("\x1b[?25l\x1b[10;20Hcursor here");
    // Give the console time to render the last of it before the program (and the session) ends.
    sleep(Duration::from_millis(300));
}
