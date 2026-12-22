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
    let ok = id_ok && items_ok && !r.items.is_empty() && r.items.len() <= MAX_REMOTE_ITEMS && bytes <= MAX_REMOTE_TEXT;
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

    fn input(items: Vec<RemoteItem>) -> RemoteInput {
        RemoteInput { session_id: 1, id: "r1".into(), items, guard: Default::default() }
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
