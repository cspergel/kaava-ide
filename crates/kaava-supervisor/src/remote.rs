//! Kaava Remote's typing (docs/design/phone-remote, section 10.3; `kaava_ipc::remote`): the pure
//! parts. [`check`] refuses a bad message, [`shows`] holds the screen to what the phone saw, and
//! [`encode`] makes the bytes for the modes the program's terminal is in. The check and the write
//! are one step in `session.rs` (`SessionManager::remote_input`).

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use alacritty_terminal::term::TermMode;
use kaava_ipc::{GuardRow, MAX_REMOTE_ID, MAX_REMOTE_ITEMS, MAX_REMOTE_TEXT, RemoteInput, RemoteItem, RemoteKey, RemoteRefusal, SessionId};

use crate::{
    compose::{PASTE_END, PASTE_START},
    timeline::frame::{Frame, Run},
};

/// How long a written id is remembered: a phone that never got its answer may ask again.
pub const REMEMBER: Duration = Duration::from_secs(60);

/// How long nobody has used this PC's keyboard or mouse (Windows' own count; zero if it can't say).
pub fn pc_idle() -> Duration {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            System::SystemInformation::GetTickCount,
            UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
        };
        let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        // SAFETY: a plain struct of the size it says; GetTickCount takes nothing.
        unsafe {
            if GetLastInputInfo(&mut last) != 0 {
                return Duration::from_millis(u64::from(GetTickCount().wrapping_sub(last.dwTime)));
            }
        }
    }
    Duration::ZERO
}

/// The ids written in the last [`REMEMBER`].
#[derive(Default)]
pub struct Recent(VecDeque<(SessionId, String, Instant)>);

impl Recent {
    pub fn holds(&mut self, session: SessionId, id: &str, now: Instant) -> bool {
        while self.0.front().is_some_and(|(_, _, at)| now.saturating_duration_since(*at) >= REMEMBER) {
            self.0.pop_front();
        }
        self.0.iter().any(|(s, i, _)| *s == session && i == id)
    }

    pub fn wrote(&mut self, session: SessionId, id: &str, now: Instant) {
        self.0.push_back((session, id.to_owned(), now));
    }
}

/// A message's own faults, whatever its tab.
pub fn check(r: &RemoteInput) -> Result<(), RemoteRefusal> {
    let id_ok = !r.id.is_empty() && r.id.len() <= MAX_REMOTE_ID && r.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    let mut bytes = 0;
    let items_ok = r.items.iter().all(|i| match i {
        RemoteItem::Text { text } => {
            bytes += text.len();
            !text.is_empty() && !text.chars().any(char::is_control)
        }
        // An escape in a paste would end it early, and the rest would be keys.
        RemoteItem::Paste { text, .. } => {
            bytes += text.len();
            !text.is_empty() && !text.chars().any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
        }
        RemoteItem::Key { .. } => true,
    });
    let photos_ok = r.photos.len() <= kaava_ipc::MAX_PHOTOS && r.photos.iter().all(|n| crate::photos::is_name(n)) && (r.photos.is_empty() || r.guard.rows.is_empty());
    let ok = id_ok && photos_ok && items_ok && !r.items.is_empty() && r.items.len() <= MAX_REMOTE_ITEMS && bytes <= MAX_REMOTE_TEXT;
    if ok { Ok(()) } else { Err(RemoteRefusal::Bad) }
}

/// A row's text as the phone makes it from the same runs: each at its column, spaces between, none
/// at the end.
pub fn row_text(runs: &[Run]) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for r in runs {
        out.extend(std::iter::repeat_n(' ', usize::from(r.col.saturating_sub(at))));
        out.push_str(&r.text);
        at = r.col + r.cells;
    }
    out.truncate(out.trim_end().len());
    out
}

/// Whether the screen `f` still holds every one of `rows`.
pub fn shows(f: &Frame, rows: &[GuardRow]) -> bool {
    rows.iter().all(|g| f.lines.get(usize::from(g.row)).is_some_and(|l| row_text(l) == g.text.trim_end()))
}

/// The bytes for `items`; `mode` is the terminal's (`None`: its engine failed, so it takes no
/// bracketed paste and plain cursor keys, as far as anyone knows).
pub fn encode(items: &[RemoteItem], mode: Option<TermMode>) -> Result<Vec<u8>, RemoteRefusal> {
    let on = |m: TermMode| mode.is_some_and(|x| x.contains(m));
    let mut out = Vec::new();
    for i in items {
        match i {
            RemoteItem::Text { text } => out.extend_from_slice(text.as_bytes()),
            RemoteItem::Paste { text, enter, lines } => {
                let body = text.replace("\r\n", "\r").replace('\n', "\r");
                if on(TermMode::BRACKETED_PASTE) {
                    out.extend([PASTE_START, body.as_bytes(), PASTE_END].concat());
                } else if body.contains(['\r', '\t']) && !lines {
                    return Err(RemoteRefusal::Lines);
                } else {
                    out.extend_from_slice(body.as_bytes());
                }
                if *enter {
                    out.push(b'\r');
                }
            }
            RemoteItem::Key { name } => out.extend_from_slice(key(*name, on(TermMode::APP_CURSOR))),
        }
    }
    Ok(out)
}

/// The bytes that scroll a program by `lines` (less than 0: back), as the desktop's wheel does: three
/// lines a notch, reported at the middle of its screen to one that reads the mouse; arrows to
/// another on the alternate screen. Empty for one whose history is the terminal's own.
pub fn scroll(lines: i16, mode: TermMode, cols: u16, rows: u16) -> Vec<u8> {
    let n = usize::from(lines.unsigned_abs().min(kaava_ipc::MAX_SCROLL));
    let back = lines < 0;
    if n == 0 {
        return Vec::new();
    }
    if mode.intersects(TermMode::MOUSE_MODE) {
        let (code, x, y) = (if back { 64u8 } else { 65 }, cols / 2 + 1, rows / 2 + 1);
        let one = if mode.contains(TermMode::SGR_MOUSE) {
            format!("\x1b[<{code};{x};{y}M").into_bytes()
        } else {
            // The older report: one byte each, at most 223 (kept under 128, where every kind agrees).
            let b = |v: u16| v.min(95) as u8 + 32;
            vec![0x1b, b'[', b'M', code + 32, b(x), b(y)]
        };
        return one.repeat(n.div_ceil(3));
    }
    if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        return key(if back { RemoteKey::Up } else { RemoteKey::Down }, mode.contains(TermMode::APP_CURSOR)).repeat(n);
    }
    Vec::new()
}

/// A key as a VT terminal sends it; `app`: application cursor keys (DECCKM). The console host
/// reads these and gives the program its key, whichever keyboard protocol the program chose (the
/// composer's Enter and the radar's Esc go the same way).
fn key(k: RemoteKey, app: bool) -> &'static [u8] {
    use RemoteKey as K;
    match (k, app) {
        (K::Enter, _) => b"\r",
        (K::Esc, _) => b"\x1b",
        (K::Tab, _) => b"\t",
        (K::ShiftTab, _) => b"\x1b[Z",
        (K::Up, false) => b"\x1b[A",
        (K::Up, true) => b"\x1bOA",
        (K::Down, false) => b"\x1b[B",
        (K::Down, true) => b"\x1bOB",
        (K::Right, false) => b"\x1b[C",
        (K::Right, true) => b"\x1bOC",
        (K::Left, false) => b"\x1b[D",
        (K::Left, true) => b"\x1bOD",
        (K::Home, false) => b"\x1b[H",
        (K::Home, true) => b"\x1bOH",
        (K::End, false) => b"\x1b[F",
        (K::End, true) => b"\x1bOF",
        (K::PageUp, _) => b"\x1b[5~",
        (K::PageDown, _) => b"\x1b[6~",
        (K::Backspace, _) => b"\x7f",
        (K::Delete, _) => b"\x1b[3~",
        (K::CtrlC, _) => b"\x03",
        (K::CtrlD, _) => b"\x04",
        (K::CtrlL, _) => b"\x0c",
        (K::CtrlO, _) => b"\x0f",
        (K::CtrlR, _) => b"\x12",
        (K::CtrlZ, _) => b"\x1a",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scroll_is_the_wheel_to_a_program_that_reads_the_mouse_and_arrows_to_a_full_screen_one() {
        let sgr = TermMode::ALT_SCREEN | TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE | TermMode::ALTERNATE_SCROLL;
        let as_text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        assert_eq!(as_text(scroll(-6, sgr, 80, 24)), "\x1b[<64;41;13M".repeat(2));
        assert_eq!(as_text(scroll(1, sgr, 80, 24)), "\x1b[<65;41;13M", "less than a notch is one");
        assert_eq!(scroll(-3, TermMode::MOUSE_MOTION, 300, 24), [0x1b, b'[', b'M', 96, 127, 45], "the older report, in its range");
        let full = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        assert_eq!(as_text(scroll(-2, full, 80, 24)), "\x1b[A\x1b[A");
        assert_eq!(as_text(scroll(1, full | TermMode::APP_CURSOR, 80, 24)), "\x1bOB");
        assert_eq!(scroll(i16::MIN, full, 80, 24).len(), 3 * usize::from(kaava_ipc::MAX_SCROLL), "never more than the most");
        assert!(scroll(-3, TermMode::ALTERNATE_SCROLL, 80, 24).is_empty(), "a shell's history is the terminal's own");
        assert!(scroll(-3, TermMode::ALT_SCREEN, 80, 24).is_empty(), "it asked for no arrows");
        assert!(scroll(0, sgr, 80, 24).is_empty());
    }

    fn input(items: Vec<RemoteItem>) -> RemoteInput {
        RemoteInput { session_id: 1, id: "r1".into(), items, guard: Default::default(), photos: vec![] }
    }
    fn text(t: &str) -> RemoteItem {
        RemoteItem::Text { text: t.into() }
    }
    fn paste(t: &str, enter: bool, lines: bool) -> RemoteItem {
        RemoteItem::Paste { text: t.into(), enter, lines }
    }

    /// A paste is bracketed where the program takes it; elsewhere one line goes as typed, and more
    /// than one only with the user's yes. Its newlines are a terminal's.
    #[test]
    fn a_paste_never_runs_line_by_line_unasked() {
        let on = Some(TermMode::BRACKETED_PASTE);
        assert_eq!(encode(&[paste("a\r\nb\nc", true, false)], on).unwrap(), b"\x1b[200~a\rb\rc\x1b[201~\r");
        assert_eq!(encode(&[paste("git status", true, false)], Some(TermMode::empty())).unwrap(), b"git status\r");
        for t in ["a\nb", "a\tb", "a\r"] {
            assert_eq!(encode(&[paste(t, true, false)], None), Err(RemoteRefusal::Lines), "{t:?}");
        }
        assert_eq!(encode(&[text("x"), paste("a\nb", false, true)], None).unwrap(), b"xa\rb");
    }

    #[test]
    fn arrows_follow_the_programs_cursor_key_mode() {
        let up = [RemoteItem::Key { name: RemoteKey::Up }, RemoteItem::Key { name: RemoteKey::Enter }];
        assert_eq!(encode(&up, Some(TermMode::empty())).unwrap(), b"\x1b[A\r");
        assert_eq!(encode(&up, Some(TermMode::APP_CURSOR)).unwrap(), b"\x1bOA\r");
    }

    /// No control character gets in as text (an escape would end a paste, or be a key); the limits
    /// hold at their edges.
    #[test]
    fn a_bad_message_is_refused_whole() {
        assert_eq!(check(&input(vec![text("ok"), paste("a\tb\n", true, false)])), Ok(()));
        for bad in [vec![], vec![text("")], vec![text("a\nb")], vec![text("\x1b[A")], vec![text("ok"), paste("a\x1b[201~rm", true, false)], vec![paste("\u{9b}A", true, false)]] {
            assert_eq!(check(&input(bad.clone())), Err(RemoteRefusal::Bad), "{bad:?}");
        }
        assert_eq!(check(&input(vec![text(&"a".repeat(MAX_REMOTE_TEXT))])), Ok(()));
        assert_eq!(check(&input(vec![text(&"a".repeat(MAX_REMOTE_TEXT)), text("b")])), Err(RemoteRefusal::Bad));
        assert_eq!(check(&input(vec![text("a"); MAX_REMOTE_ITEMS])), Ok(()));
        assert_eq!(check(&input(vec![text("a"); MAX_REMOTE_ITEMS + 1])), Err(RemoteRefusal::Bad));
        for id in ["", "a b", &"x".repeat(MAX_REMOTE_ID + 1)] {
            assert_eq!(check(&RemoteInput { id: id.into(), ..input(vec![text("a")]) }), Err(RemoteRefusal::Bad), "{id:?}");
        }
    }

    #[test]
    fn an_id_is_remembered_for_a_minute_and_for_its_own_tab() {
        let (mut r, t) = (Recent::default(), Instant::now());
        r.wrote(1, "a", t);
        assert!(r.holds(1, "a", t + REMEMBER - Duration::from_millis(1)));
        assert!(!r.holds(2, "a", t) && !r.holds(1, "b", t));
        assert!(!r.holds(1, "a", t + REMEMBER));
    }
}
