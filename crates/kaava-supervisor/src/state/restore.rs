//! Showing a saved screen again (Phase 1 plan, Task 8; the persistence research §3.6, §5.2): what a
//! client attached to a restored session is sent.
//!
//! - **The stored stream** is the attach frame as it is (it was the engine's snapshot: a VT stream
//!   that rebuilds the whole terminal in one just reset), after `snapshot::audit` has passed it. No
//!   engine is built to show it.
//! - **A view-only reset** follows it: the mouse modes (1000, 1002, 1003, 1005, 1006), focus
//!   reporting (1004) and bracketed paste (2004) off, so a dead program's modes do not take the
//!   user's clicks. Cells, cursor and screen are untouched: the text can be selected and copied.
//! - **The marker line**, Windows Terminal's own (`ESC[100;37m  [Restored <date> <time>]ESC[K ESC[m
//!   CRLF`), only after a stream that ended on the main screen (D18): on Claude Code's fullscreen
//!   frame (the alternate screen) it would scroll the frame.
//! - **A notice instead** of a screen that will not open (P6): unreadable (another Windows sign-in,
//!   a lost key) or damaged.

use super::{keys, snapshots::Snapshot};

/// Turns off what lets a dead program take input: mouse 1000/1002/1003/1005/1006, focus 1004,
/// bracketed paste 2004. Nothing else.
pub const VIEW_RESET: &[u8] = b"\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?1004l\x1b[?2004l";

/// The notice for a saved screen whose key will not unwrap.
pub const UNREADABLE: &str = "[Saved screen can't be opened: it was saved under another Windows sign-in or the key was lost]";
/// The notice for a saved screen that was changed or cut short.
pub const DAMAGED: &str = "[Saved screen was damaged]";

/// `YYYY-MM-DD HH:MM`, local time, at `unix_ms`.
pub fn local_stamp(unix_ms: i64) -> String {
    stamp_of(keys::local_ms(unix_ms))
}

/// `YYYY-MM-DD HH:MM` of a wall clock reading given as Unix ms.
pub fn stamp_of(local_ms: i64) -> String {
    let (h, m) = keys::hour_minute_of(local_ms);
    format!("{} {h:02}:{m:02}", keys::day_of(local_ms))
}

/// Windows Terminal's marker line, at column 0.
pub fn marker(saved_at_ms: i64) -> Vec<u8> {
    format!("\r\x1b[100;37m  [Restored {}]\x1b[K\x1b[m\r\n", local_stamp(saved_at_ms)).into_bytes()
}

/// What a client attached to a restored session is sent after `Attached`: the stream, the view
/// reset, and the marker on a main-screen stream. `Err` with the notice if the stream does not pass
/// the audit (a buggy or tampered record).
pub fn view(snap: &Snapshot, saved_at_ms: i64) -> Result<Vec<u8>, &'static str> {
    if crate::engine::snapshot::audit(&snap.stream).is_err() {
        return Err(DAMAGED);
    }
    let mut out = Vec::with_capacity(snap.stream.len() + VIEW_RESET.len() + 64);
    out.extend_from_slice(&snap.stream);
    out.extend_from_slice(VIEW_RESET);
    if !snap.alt_screen {
        out.extend_from_slice(&marker(saved_at_ms));
    }
    Ok(out)
}

/// What a shell continued under its old screen gets between that screen and its new shell (D3,
/// the persistence research §5.2): the alternate screen left if it was up, a soft reset (DECSTR),
/// and off for mouse, focus, bracketed paste, application cursor and keypad, the kitty keyboard
/// flags 0 and the title cleared, so no mode of the dead program reaches the new one. (Windows
/// Terminal needs none of this: it never saves modes.)
pub fn continue_reset(alt_screen: bool) -> Vec<u8> {
    let mut v = Vec::with_capacity(96);
    if alt_screen {
        v.extend_from_slice(b"\x1b[?1049l");
    }
    v.extend_from_slice(b"\x1b[!p");
    // Autowrap on and the cursor shown, as a fresh terminal has them (soft resets differ on both).
    v.extend_from_slice(b"\x1b[?7h\x1b[?25h");
    v.extend_from_slice(VIEW_RESET);
    v.extend_from_slice(b"\x1b[?1l\x1b>");
    v.extend_from_slice(b"\x1b[=0;1u");
    v.extend_from_slice(b"\x1b]2;\x07");
    v
}

/// The line a continued shell gets when its folder is gone: where it starts instead.
pub fn folder_gone(old: &str, new: &str) -> Vec<u8> {
    notice(&format!("[{old} is gone: this shell starts in {new}]"))
}

/// A notice as a whole screen: on a terminal just reset, dim, on its own line.
pub fn notice(text: &str) -> Vec<u8> {
    format!("\x1b[2m{text}\x1b[m\r\n").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    fn snap(alt: bool, stream: Vec<u8>) -> Snapshot {
        Snapshot { stream, cols: 80, rows: 24, stream_offset: 0, kitty_flags: 0, alt_screen: alt, width_table: 1 }
    }

    /// An engine's snapshot after `output`.
    fn stream_of(output: &[u8]) -> Vec<u8> {
        let mut e = Engine::new(80, 24);
        e.feed(output);
        e.settle();
        let mut v = Vec::new();
        e.snapshot(&mut v);
        v
    }

    #[test]
    fn the_view_reset_turns_off_the_input_modes_and_changes_no_cell() {
        let s = stream_of(b"\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[?1004hhello\r\nworld");
        let mut before = Engine::new(80, 24);
        before.feed(&s);
        let mut after = Engine::new(80, 24);
        after.feed(&s);
        after.feed(VIEW_RESET);
        before.settle();
        after.settle();
        let text = |e: &Engine| -> Vec<String> {
            use alacritty_terminal::{
                grid::Dimensions,
                index::{Column, Line},
            };
            let t = e.term();
            (0..t.screen_lines() as i32).map(|r| (0..t.columns()).map(|c| t.grid()[Line(r)][Column(c)].c).collect::<String>().trim_end().to_owned()).collect()
        };
        assert_eq!(text(&after), text(&before), "a cell changed");
        assert_eq!(text(&after)[..2], ["hello".to_string(), "world".to_string()]);
        assert_eq!(after.cursor_report(), before.cursor_report(), "the cursor moved");
        use alacritty_terminal::term::TermMode;
        for m in [TermMode::MOUSE_REPORT_CLICK, TermMode::SGR_MOUSE, TermMode::BRACKETED_PASTE, TermMode::FOCUS_IN_OUT] {
            assert!(before.mode().contains(m), "the stream lost {m:?}");
            assert!(!after.mode().contains(m), "{m:?} stayed on");
        }
    }

    #[test]
    fn the_marker_goes_after_a_main_screen_stream_and_not_after_an_alternate_screen_one() {
        let main = view(&snap(false, stream_of(b"PS C:\\> ")), 1_764_072_000_000).unwrap();
        assert!(main.ends_with(b"\x1b[K\x1b[m\r\n"));
        let want = format!("\x1b[100;37m  [Restored {}]", local_stamp(1_764_072_000_000));
        assert!(String::from_utf8_lossy(&main).contains(&want), "{:?}", String::from_utf8_lossy(&main));
        let alt = view(&snap(true, stream_of(b"\x1b[?1049hClaude's frame")), 1_764_072_000_000).unwrap();
        assert!(!String::from_utf8_lossy(&alt).contains("[Restored"), "a marker over a fullscreen frame");
        assert!(alt.ends_with(VIEW_RESET));
    }

    #[test]
    fn a_stream_that_fails_the_audit_is_damaged() {
        // A query has no place in a snapshot (it would be answered by the client).
        assert_eq!(view(&snap(false, b"\x1b[6n".to_vec()), 0), Err(DAMAGED));
        assert_eq!(view(&snap(false, vec![0xff, 0xfe]), 0), Err(DAMAGED), "not UTF-8");
    }

    /// E7: after the continue reset, no mode of the dead program is left on: the engine's modes
    /// are a fresh engine's, whatever the stream had set (the alternate screen included).
    #[test]
    fn the_continue_reset_leaves_a_fresh_engines_modes() {
        let fresh = Engine::new(80, 24).mode();
        for (alt, output) in [
            (false, &b"\x1b[?1000h\x1b[?1003h\x1b[?1006h\x1b[?2004h\x1b[?1004h\x1b[?1h\x1b=\x1b[?7lPS C:\\> "[..]),
            (true, &b"\x1b[?1049h\x1b[?1002h\x1b[?1hthe fullscreen frame"[..]),
            (false, &b"\x1b]2;a title\x07\x1b[?25lhidden cursor"[..]),
        ] {
            let stream = stream_of(output);
            let mut e = Engine::restore(80, 24, &stream);
            e.feed(&continue_reset(alt));
            e.settle();
            assert_eq!(e.mode(), fresh, "modes left on after {:?}", String::from_utf8_lossy(output));
            assert!(e.term().title().is_none_or(str::is_empty), "the title was kept");
        }
    }

    #[test]
    fn a_stamp_is_a_date_and_a_time() {
        assert_eq!(stamp_of(1_764_028_800_000 + 21 * 3_600_000 + 7 * 60_000), "2025-11-25 21:07");
        assert_eq!(stamp_of(1_764_028_800_000 - 60_000), "2025-11-24 23:59");
        let t = 1_764_072_000_000;
        assert_eq!(local_stamp(t), stamp_of(keys::local_ms(t)), "the stamp is of this PC's local reading");
    }
}
