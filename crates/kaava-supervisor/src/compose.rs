//! The send primitive (docs/plans/2026-11-26-master-controller.md, M1.1): Kaava types into a
//! Claude tab only when typing is safe, and types exactly what the user wrote. Pure: the session
//! reads a [`Recipient`] under its lock, asks [`check`], and writes only on [`Verdict::Type`], in
//! the same lock hold ([`crate::session::SessionManager::type_checked`]). Nothing here has a clock
//! or a thread; every call is given the time.
//!
//! **What is typed** ([`paste`]): `ESC[200~`, the text with each newline a CR (as a paste of it
//! would be), `ESC[201~`, then Enter (`CR`). Nothing else: no prefix, no flag, no setting. A text
//! with any other control character is refused whole (an `ESC[201~` inside it would end the paste
//! early and type the rest as keys).
//!
//! **When** ([`check`], the plan's MC2 and MC3), in this order:
//! 1. a **Claude tab** (a shell is never a recipient: text there runs commands);
//! 2. **not ended**;
//! 3. to more than one tab, the text does not start with `/`, `!` or `#` (a slash command, a shell
//!    command or a memory note would run in every session);
//! 4. **not at Claude Code's folder trust dialog** ([`crate::agents::claude::trust`]: a new folder's
//!    first-run question, on its screen). A message that may wait waits for the user to answer it
//!    in the tab (`trust_folder`); Kaava never does, and nothing is typed while it shows, "Send
//!    now" included. If Claude exits there, the held message is cancelled;
//! 5. **linked** to its conversation, running, and its first screen drawn (while it is still
//!    starting a message waits, if it may; a tab that will never link is skipped);
//! 6. its program has **bracketed paste** on (`?2004`, which Claude Code sets);
//! 7. its state is **settled** (a change not yet held for 300 ms waits);
//! 8. not **Needs you** (keys typed into a permission dialog can answer it). A tab that has not
//!    reached its prompt yet (`prompt_seen`) is still starting: a dialog there (a first run's) holds
//!    a message that may wait, as starting does, rather than skipping it;
//! 9. **Working** only if the message may go now (Claude queues it); otherwise it waits;
//! 10. **no draft:** nothing printable typed by the user since their last Enter, Esc or Ctrl+C
//!     ([`Draft`]; Kaava's own writes are never counted);
//! 11. no key from the user in the last [`RECENT_KEYS`] (a draft the tracker can't see, as one
//!     recalled with Up, is still guarded). A message held for this is checked again when the
//!     window ends ([`Draft::typing_until`]), as the user's key that answered a dialog changes
//!     nothing on the screen after it.
//!
//! A message that **waits** is checked again at each change of the recipient's settled state (and
//! of its link) and typed at the first that passes. While it waits, a Needs you, a draft or a key
//! keeps it waiting; only what can never change (a shell, an end, no bracketed paste, a command to
//! many) skips it then.
//!
//! **For other features** (the radar's Interrupt, the review card's Ask for changes, the
//! forecaster's Lower effort…): `compose` messages go through [`check`] as they are; a feature that
//! types something other than a paste (Interrupt's Esc) gives
//! [`crate::session::SessionManager::type_checked`] its own rule over the same [`Recipient`].
use std::time::{Duration, Instant};

use kaava_ipc::{LinkState, MAX_COMPOSE_BYTES, MAX_COMPOSE_ID, MAX_RECIPIENTS, Program, ReceiptReason, SessionId};

use crate::timeline::capture::Phase;

/// A key from the user this recently makes a tab a recipient to skip, even with no draft seen
/// (the plan's risk 2).
pub const RECENT_KEYS: Duration = Duration::from_secs(2);

/// What [`check`] reads of a recipient, under its session's lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipient {
    pub program: Program,
    /// Its process has ended (or it is a restored tab, with none).
    pub ended: bool,
    /// Its process runs and takes input (false while it is starting).
    pub running: bool,
    /// Its link to its conversation, as last told (`None`: none yet).
    pub link: Option<LinkState>,
    /// Its program has bracketed paste on (`None`: its terminal state can't say).
    pub bracketed_paste: Option<bool>,
    /// What its settled signals say (`None`: nothing yet).
    pub phase: Option<Phase>,
    /// Its signals changed and have not settled yet.
    pub settling: bool,
    /// The user has typed into its prompt and not sent it ([`Draft::dirty`]).
    pub draft: bool,
    /// The user pressed a key in it in the last [`RECENT_KEYS`].
    pub typing: bool,
    /// Kaava holds its messages (Hold; the radar plan, Task 6): none is typed until it's released.
    pub on_hold: bool,
    /// Its screen shows Claude Code's folder trust dialog ([`crate::agents::claude::trust`]).
    pub trust_dialog: bool,
    /// Its settled state has been Idle (its prompt) at least once since it started.
    pub prompt_seen: bool,
}

/// What may be done with one recipient's copy of a message, now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Type it now.
    Type,
    /// Keep it waiting, for this reason.
    Hold(ReceiptReason),
    /// Never type it, for this reason.
    Skip(ReceiptReason),
}

/// How a message may be typed into a recipient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rule {
    /// It goes to more than one tab.
    pub many: bool,
    /// Its text starts with `/`, `!` or `#` ([`is_command`]).
    pub command: bool,
    /// A Working recipient's copy waits for its turn to end (the client's `hold`).
    pub wait: bool,
    /// It is waiting already: this is a check again.
    pub held: bool,
}

/// The plan's MC2 and MC3 for one recipient (see the module docs for the order).
pub fn check(r: &Recipient, rule: Rule) -> Verdict {
    use ReceiptReason as R;
    // Waiting is for what passes: a copy that may wait (a held one, or one the client let wait)
    // waits; one that may not is skipped.
    let wait_or_skip = |may: bool, why| if may { Verdict::Hold(why) } else { Verdict::Skip(why) };
    if !crate::agents::for_program(r.program).is_some_and(|a| a.caps().composer) {
        return Verdict::Skip(R::NotClaude);
    }
    if r.ended {
        return Verdict::Skip(R::Ended);
    }
    if rule.many && rule.command {
        return Verdict::Skip(R::CommandToMany);
    }
    // The folder trust dialog: never a key while it shows (one could answer it); a message that
    // may wait waits for the user's answer, whatever the link says.
    if r.trust_dialog {
        return wait_or_skip(rule.wait || rule.held, R::TrustFolder);
    }
    if r.link == Some(LinkState::NotLinked) {
        return Verdict::Skip(R::NotLinked);
    }
    if !r.running || r.link != Some(LinkState::Linked) || r.phase.is_none() {
        return wait_or_skip(rule.wait || rule.held, R::Starting);
    }
    if r.bracketed_paste != Some(true) {
        return Verdict::Skip(R::NoBracketedPaste);
    }
    // Hold (the radar plan, Task 6): a copy that may wait waits until it's released, "Send now"
    // included; one that may not is skipped.
    if r.on_hold {
        return wait_or_skip(rule.wait || rule.held, R::OnHold);
    }
    if r.settling {
        // Whatever it settles to is checked then: never typed while it may be turning Needs you.
        return Verdict::Hold(R::Settling);
    }
    match r.phase {
        // A dialog before its first prompt is part of its start (a first run's): a message that
        // may wait waits for its prompt.
        Some(Phase::NeedsYou) => return wait_or_skip(rule.held || (rule.wait && !r.prompt_seen), R::NeedsYou),
        Some(Phase::Working) if rule.wait => return Verdict::Hold(R::Working),
        _ => {}
    }
    if r.draft {
        return wait_or_skip(rule.held, R::Draft);
    }
    if r.typing {
        return wait_or_skip(rule.held, R::Typing);
    }
    Verdict::Type
}

/// The key [`interrupt`] allows: Esc, one byte.
pub const ESC: &[u8] = b"\x1b";

/// **Interrupt's rule** (the radar plan, Task 6; X8), for
/// [`crate::session::SessionManager::type_checked`] with [`ESC`]: a linked, running Claude tab
/// whose state is settled **Working**, and nothing else. Never Needs you (Esc answers the dialog),
/// never Idle (Esc at the prompt clears the user's draft), never while its state is still changing
/// (it may be turning Needs you). Never held: it's typed now or refused. A draft or a recent key
/// doesn't refuse it: the user asked for it with a click, and Esc while working stops the turn.
/// Hold doesn't refuse it either: Hold is about Kaava's messages, and Interrupt is the user's own.
pub fn interrupt(r: &Recipient) -> Verdict {
    use ReceiptReason as R;
    if !crate::agents::for_program(r.program).is_some_and(|a| a.caps().composer) {
        return Verdict::Skip(R::NotClaude);
    }
    if r.ended {
        return Verdict::Skip(R::Ended);
    }
    if r.trust_dialog {
        return Verdict::Skip(R::TrustFolder);
    }
    if r.link == Some(LinkState::NotLinked) {
        return Verdict::Skip(R::NotLinked);
    }
    if !r.running || r.link != Some(LinkState::Linked) || r.phase.is_none() {
        return Verdict::Skip(R::Starting);
    }
    if r.settling {
        return Verdict::Skip(R::Settling);
    }
    match r.phase {
        Some(Phase::Working) => Verdict::Type,
        Some(Phase::NeedsYou) => Verdict::Skip(R::NeedsYou),
        _ => Verdict::Skip(R::NotWorking),
    }
}

/// The text starts (after any spaces) with `/`, `!` or `#`: Claude Code reads it as a slash
/// command, a shell command or a memory note.
pub fn is_command(text: &str) -> bool {
    text.trim_start().starts_with(['/', '!', '#'])
}

pub const PASTE_START: &[u8] = b"\x1b[200~";
pub const PASTE_END: &[u8] = b"\x1b[201~";

/// The bytes typed for `text`: a bracketed paste of it, each newline (`CRLF`, `LF`, `CR`) a `CR`
/// as a terminal pastes it, then Enter. Refused: an empty text (or only spaces), one over
/// [`MAX_COMPOSE_BYTES`], and one with a control character other than a tab or a newline (C0, DEL
/// and C1: an escape would end the paste early, and the rest would be typed as keys).
pub fn paste(text: &str) -> Result<Vec<u8>, String> {
    if text.trim().is_empty() {
        return Err("nothing to send: the text is empty".into());
    }
    if text.len() > MAX_COMPOSE_BYTES {
        return Err(format!("the text is {} bytes; at most {MAX_COMPOSE_BYTES} may be sent", text.len()));
    }
    if let Some(c) = text.chars().find(|&c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')) {
        return Err(format!("the text holds a control character (U+{:04X}); only tabs and newlines may be sent", c as u32));
    }
    let body = text.replace("\r\n", "\r").replace('\n', "\r");
    Ok([PASTE_START, body.as_bytes(), PASTE_END, b"\r"].concat())
}

/// A `compose` message's checks before any recipient's (an error, and nothing typed anywhere):
/// its id, its recipients (repeats dropped, order kept) and its text, made into the bytes to type.
pub fn message(id: &str, to: &[SessionId], text: &str) -> Result<(Vec<SessionId>, Vec<u8>), String> {
    if id.is_empty() || id.len() > MAX_COMPOSE_ID || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) {
        return Err(format!("bad message id {id:?}: 1 to {MAX_COMPOSE_ID} of A-Z a-z 0-9 - _ ."));
    }
    let mut seen = Vec::with_capacity(to.len());
    for &s in to {
        if !seen.contains(&s) {
            seen.push(s);
        }
    }
    if seen.is_empty() || seen.len() > MAX_RECIPIENTS {
        return Err(format!("a message goes to 1 to {MAX_RECIPIENTS} sessions, not {}", seen.len()));
    }
    Ok((seen, paste(text)?))
}

/// Whether the user has typed into a session's prompt and not sent it, and when they last pressed
/// a key there, from every byte the user sent it (Kaava's own writes never come here). Reads the
/// encodings a Kaava terminal sends: plain text and VT keys, win32-input-mode key records (`CSI
/// Vk;Sc;Uc;Kd;Cs;Rc _`), kitty keys (`CSI code;mods u`) and bracketed pastes. Replies to the
/// program's queries, focus and mouse reports are not keys.
///
/// - **Dirty:** printable text (typed or pasted), a newline in the prompt (Shift+Enter, Ctrl+Enter,
///   Alt+Enter, Ctrl+J, a `\` before Enter), and Up or Down (history brings text back).
/// - **Clean:** Enter (sends it), Esc, Ctrl+C.
/// - Anything else (Backspace, Tab, Left, Right) leaves it as it was: it can't say the prompt is
///   empty.
#[derive(Debug, Default, Clone)]
pub struct Draft {
    dirty: bool,
    last_key: Option<Instant>,
    /// The last character typed was `\` (Claude Code reads `\` then Enter as a newline).
    backslash: bool,
    /// Inside a bracketed paste.
    pasting: bool,
    /// An escape sequence cut off at the end of the last input, kept for the next.
    pending: Vec<u8>,
}

/// An unfinished escape sequence longer than this is dropped, not kept for the next input.
const PENDING_MAX: usize = 256;

impl Draft {
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// The user pressed a key within [`RECENT_KEYS`] before `now`.
    pub fn typing(&self, now: Instant) -> bool {
        self.last_key.is_some_and(|at| now.saturating_duration_since(at) < RECENT_KEYS)
    }

    /// When [`Self::typing`] turns false (`None`: no key yet).
    pub fn typing_until(&self) -> Option<Instant> {
        self.last_key.map(|at| at + RECENT_KEYS)
    }

    /// The user sent `bytes` to the session at `now`.
    pub fn input(&mut self, bytes: &[u8], now: Instant) {
        let joined;
        let buf = if self.pending.is_empty() {
            bytes
        } else {
            joined = [std::mem::take(&mut self.pending).as_slice(), bytes].concat();
            &joined[..]
        };
        let mut i = 0;
        while i < buf.len() {
            if self.pasting {
                if buf[i..].starts_with(PASTE_END) {
                    self.pasting = false;
                    i += PASTE_END.len();
                } else if buf[i] == 0x1b && PASTE_END.starts_with(&buf[i..]) {
                    self.keep(&buf[i..]);
                    return;
                } else {
                    self.dirty = true;
                    self.last_key = Some(now);
                    i += 1;
                }
                continue;
            }
            let b = buf[i];
            if b != 0x1b {
                self.byte(b, now);
                i += 1;
                continue;
            }
            match sequence(&buf[i..]) {
                Seq::Incomplete => {
                    // A lone ESC at the end of an input is the Esc key (a terminal sends each key's
                    // bytes in one piece); anything longer waits for the rest.
                    if buf.len() - i == 1 {
                        self.clean(now);
                    } else {
                        self.keep(&buf[i..]);
                    }
                    return;
                }
                Seq::Done(len, seq) => {
                    self.seq(seq, now);
                    i += len;
                }
            }
        }
    }

    fn keep(&mut self, rest: &[u8]) {
        if rest.len() <= PENDING_MAX {
            self.pending = rest.to_vec();
        }
    }

    fn clean(&mut self, now: Instant) {
        (self.dirty, self.backslash, self.last_key) = (false, false, Some(now));
    }

    fn typed(&mut self, c: u32, now: Instant) {
        (self.dirty, self.backslash, self.last_key) = (true, c == u32::from(b'\\'), Some(now));
    }

    fn newline(&mut self, now: Instant) {
        (self.dirty, self.backslash, self.last_key) = (true, false, Some(now));
    }

    fn enter(&mut self, now: Instant) {
        if self.backslash { self.newline(now) } else { self.clean(now) }
    }

    fn key(&mut self, now: Instant) {
        self.last_key = Some(now);
    }

    /// A byte outside any escape sequence.
    fn byte(&mut self, b: u8, now: Instant) {
        match b {
            b'\r' => self.enter(now),
            b'\n' => self.newline(now), // Ctrl+J, Ctrl+Enter
            0x03 => self.clean(now),    // Ctrl+C
            0x20..=0x7e | 0x80.. => self.typed(u32::from(b), now),
            _ => self.key(now), // Backspace, Tab, other Ctrl keys
        }
    }

    fn seq(&mut self, seq: Kind, now: Instant) {
        match seq {
            Kind::PasteStart => {
                self.pasting = true;
                self.key(now);
            }
            Kind::UpDown => self.newline(now),
            Kind::AltEnter => self.newline(now),
            Kind::OtherKey => self.key(now),
            Kind::Report => {}
            Kind::Win32 { vk, uc, down, mods } => {
                if !down {
                    return;
                }
                match uc {
                    13 if mods & (SHIFT | CTRL | ALT) != 0 => self.newline(now),
                    13 => self.enter(now),
                    10 => self.newline(now),
                    27 | 3 => self.clean(now),
                    _ if vk == VK_UP || vk == VK_DOWN => self.newline(now),
                    c if c >= 0x20 && c != 0x7f && mods & CTRL == 0 => self.typed(c, now),
                    _ => self.key(now),
                }
            }
            Kind::Kitty { code, mods, release } => {
                if release {
                    return;
                }
                let (shift, alt, ctrl, sup) = (mods & 1 != 0, mods & 2 != 0, mods & 4 != 0, mods & 8 != 0);
                match code {
                    13 if shift || alt || ctrl || sup => self.newline(now),
                    13 => self.enter(now),
                    27 => self.clean(now),
                    99 | 67 if ctrl => self.clean(now),
                    c if c >= 0x20 && c != 0x7f && !(0xe000..=0xf8ff).contains(&c) && !(alt || ctrl || sup) => self.typed(c, now),
                    _ => self.key(now),
                }
            }
        }
    }
}

const VK_UP: u32 = 0x26;
const VK_DOWN: u32 = 0x28;
/// Win32 `dwControlKeyState`: either Shift, either Ctrl, either Alt.
const SHIFT: u32 = 0x10;
const CTRL: u32 = 0x04 | 0x08;
const ALT: u32 = 0x01 | 0x02;

/// What an escape sequence the user's terminal sent is, to [`Draft`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    PasteStart,
    UpDown,
    AltEnter,
    /// A key that is no text (an arrow, Home, an F-key, Alt+letter).
    OtherKey,
    /// A reply to a query, a focus or mouse report, a string: no key.
    Report,
    Win32 { vk: u32, uc: u32, down: bool, mods: u32 },
    /// `mods`: the kitty modifier bits (its value less 1).
    Kitty { code: u32, mods: u32, release: bool },
}

enum Seq {
    Incomplete,
    Done(usize, Kind),
}

/// The escape sequence at the start of `s` (which starts with ESC): its length and what it is.
fn sequence(s: &[u8]) -> Seq {
    let Some(&next) = s.get(1) else { return Seq::Incomplete };
    match next {
        b'[' => {
            let Some(end) = s[2..].iter().position(|b| (0x40..=0x7e).contains(b)) else { return Seq::Incomplete };
            let (params, fin) = (&s[2..2 + end], s[2 + end]);
            Seq::Done(3 + end, csi(params, fin))
        }
        b'O' => match s.get(2) {
            None => Seq::Incomplete,
            Some(b'A' | b'B') => Seq::Done(3, Kind::UpDown),
            Some(_) => Seq::Done(3, Kind::OtherKey),
        },
        // OSC, DCS, APC, PM, SOS: a string to BEL or ST, never a key.
        b']' | b'P' | b'_' | b'^' | b'X' => {
            let mut j = 2;
            while j < s.len() {
                if s[j] == 0x07 {
                    return Seq::Done(j + 1, Kind::Report);
                }
                if s[j] == 0x1b && s.get(j + 1) == Some(&b'\\') {
                    return Seq::Done(j + 2, Kind::Report);
                }
                j += 1;
            }
            Seq::Incomplete
        }
        b'\r' => Seq::Done(2, Kind::AltEnter),
        _ => Seq::Done(2, Kind::OtherKey), // Alt+key
    }
}

/// A CSI sequence's meaning, by its parameters and final byte.
fn csi(params: &[u8], fin: u8) -> Kind {
    let text = std::str::from_utf8(params).unwrap_or("");
    // Each parameter's first sub-parameter (`:`-separated), empty as 0.
    let nums: Vec<Vec<u32>> = text.split(';').map(|p| p.split(':').map(|n| n.parse().unwrap_or(0)).collect()).collect();
    let at = |i: usize, j: usize, default: u32| nums.get(i).and_then(|p| p.get(j)).copied().filter(|&n| n != 0).unwrap_or(default);
    let private = params.first().is_some_and(|b| b"<=>?".contains(b));
    match fin {
        b'~' if text == "200" => Kind::PasteStart,
        b'A' | b'B' if !private => Kind::UpDown,
        b'_' if !private => Kind::Win32 { vk: at(0, 0, 0), uc: at(2, 0, 0), down: at(3, 0, 0) == 1, mods: at(4, 0, 0) },
        b'u' if !private => Kind::Kitty { code: at(0, 0, 0), mods: at(1, 0, 1) - 1, release: at(1, 1, 1) == 3 },
        // Cursor position, device attributes, mode reports, focus, mouse: replies and reports.
        b'R' | b'c' | b'n' | b'y' | b'I' | b'O' | b'M' | b'm' | b't' => Kind::Report,
        _ if private => Kind::Report,
        _ => Kind::OtherKey, // Home, End, Left, Right, Delete, F-keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ReceiptReason as R;

    /// A linked Claude tab at its prompt: settled Idle, bracketed paste on, no draft.
    fn ready() -> Recipient {
        Recipient {
            program: Program::Claude,
            ended: false,
            running: true,
            link: Some(LinkState::Linked),
            bracketed_paste: Some(true),
            phase: Some(Phase::Idle),
            settling: false,
            draft: false,
            typing: false,
            on_hold: false,
            trust_dialog: false,
            prompt_seen: true,
        }
    }

    // ---- The radar's Interrupt and Hold (its plan, Task 6) ----

    /// X8: Esc only into a settled Working, linked, running Claude tab; every other state refused,
    /// each named.
    #[test]
    fn interrupt_types_only_into_a_settled_working_claude_tab() {
        let working = Recipient { phase: Some(Phase::Working), ..ready() };
        assert_eq!(interrupt(&working), Verdict::Type);
        // A click is no key: a draft, a key just pressed, or Hold don't refuse it.
        for (what, r) in [("a draft", Recipient { draft: true, ..working.clone() }), ("typing", Recipient { typing: true, ..working.clone() }), ("held", Recipient { on_hold: true, ..working.clone() }), ("no bracketed paste", Recipient { bracketed_paste: Some(false), ..working.clone() })] {
            assert_eq!(interrupt(&r), Verdict::Type, "{what}");
        }
        let cases: Vec<(&str, Recipient, R)> = vec![
            ("idle", ready(), R::NotWorking),
            ("needs you", Recipient { phase: Some(Phase::NeedsYou), ..ready() }, R::NeedsYou),
            ("settling, from working", Recipient { settling: true, ..working.clone() }, R::Settling),
            ("settling, from idle", Recipient { settling: true, ..ready() }, R::Settling),
            ("a shell, working", Recipient { program: Program::Shell, ..working.clone() }, R::NotClaude),
            ("ended", Recipient { ended: true, ..working.clone() }, R::Ended),
            ("not linked", Recipient { link: Some(LinkState::NotLinked), ..working.clone() }, R::NotLinked),
            ("link pending", Recipient { link: Some(LinkState::Pending), ..working.clone() }, R::Starting),
            ("no link yet", Recipient { link: None, ..working.clone() }, R::Starting),
            ("not running", Recipient { running: false, ..working.clone() }, R::Starting),
            ("no screen yet", Recipient { phase: None, ..ready() }, R::Starting),
        ];
        for (what, r, why) in cases {
            assert_eq!(interrupt(&r), Verdict::Skip(why), "{what}");
        }
        assert_eq!(ESC, b"\x1b");
    }

    /// Hold: every copy that may wait waits (`on_hold`), "Send now" included; one that may not is
    /// skipped; what never changes is still skipped for its own reason first.
    #[test]
    fn a_held_session_gets_no_message_until_released() {
        let held = Recipient { on_hold: true, ..ready() };
        assert_eq!(check(&held, ONE), Verdict::Hold(R::OnHold));
        assert_eq!(check(&held, Rule { held: true, ..ONE }), Verdict::Hold(R::OnHold), "a waiting copy");
        assert_eq!(check(&held, Rule { held: true, wait: false, ..ONE }), Verdict::Hold(R::OnHold), "Send now on a waiting copy");
        assert_eq!(check(&held, Rule { wait: false, ..ONE }), Verdict::Skip(R::OnHold), "a copy that may not wait");
        assert_eq!(check(&Recipient { phase: Some(Phase::Working), ..held.clone() }, ONE), Verdict::Hold(R::OnHold));
        assert_eq!(check(&Recipient { program: Program::Shell, ..held.clone() }, ONE), Verdict::Skip(R::NotClaude));
        assert_eq!(check(&Recipient { ended: true, ..held.clone() }, ONE), Verdict::Skip(R::Ended));
        assert_eq!(check(&Recipient { bracketed_paste: Some(false), ..held.clone() }, ONE), Verdict::Skip(R::NoBracketedPaste));
        // The boundary: released, the same recipient is typed into.
        assert_eq!(check(&Recipient { on_hold: false, ..held }, ONE), Verdict::Type);
    }

    const ONE: Rule = Rule { many: false, command: false, wait: true, held: false };

    /// A new folder's tab at Claude Code's trust dialog: never typed into, "Send now" and a linked
    /// tab included; a copy that may wait waits for the user's answer (`trust_folder`), and is typed
    /// at the prompt after it. Interrupt (Esc) never: Esc there answers "No, exit".
    #[test]
    fn the_trust_dialog_holds_a_message_and_is_never_typed_into() {
        // As it is at the dialog: no pid file yet (no link), its cursor hidden, no prompt seen.
        let dialog = Recipient { trust_dialog: true, link: Some(LinkState::Pending), phase: Some(Phase::NeedsYou), prompt_seen: false, ..ready() };
        let held = Rule { held: true, ..ONE };
        assert_eq!(check(&dialog, ONE), Verdict::Hold(R::TrustFolder));
        assert_eq!(check(&dialog, held), Verdict::Hold(R::TrustFolder));
        assert_eq!(check(&dialog, Rule { wait: false, ..held }), Verdict::Hold(R::TrustFolder), "Send now on a waiting copy");
        assert_eq!(check(&dialog, Rule { wait: false, ..ONE }), Verdict::Skip(R::TrustFolder), "a copy that may not wait");
        assert_eq!(check(&Recipient { link: Some(LinkState::Linked), ..dialog.clone() }, ONE), Verdict::Hold(R::TrustFolder), "linked, still at the dialog");
        assert_eq!(check(&Recipient { phase: Some(Phase::Idle), link: Some(LinkState::Linked), ..dialog.clone() }, ONE), Verdict::Hold(R::TrustFolder), "whatever its signals say");
        assert_eq!(interrupt(&Recipient { phase: Some(Phase::Working), link: Some(LinkState::Linked), ..dialog.clone() }), Verdict::Skip(R::TrustFolder));
        // What never changes still wins.
        assert_eq!(check(&Recipient { ended: true, ..dialog.clone() }, held), Verdict::Skip(R::Ended));
        assert_eq!(check(&Recipient { program: Program::Shell, ..dialog.clone() }, held), Verdict::Skip(R::NotClaude));
        // Answered: the pid file links it; at its settled prompt the held copy is typed.
        let after = Recipient { trust_dialog: false, link: Some(LinkState::Linked), phase: Some(Phase::Idle), prompt_seen: true, ..dialog };
        assert_eq!(check(&after, held), Verdict::Type);
    }

    /// A dialog before a tab's first prompt (a first run's, after the trust question) holds a
    /// message that may wait, as starting does; once it has been at its prompt, a dialog skips a
    /// new message as before.
    #[test]
    fn a_dialog_before_the_first_prompt_holds_a_message_that_may_wait() {
        let first = Recipient { phase: Some(Phase::NeedsYou), prompt_seen: false, ..ready() };
        assert_eq!(check(&first, ONE), Verdict::Hold(R::NeedsYou));
        assert_eq!(check(&first, Rule { wait: false, ..ONE }), Verdict::Skip(R::NeedsYou), "a copy that may not wait");
        assert_eq!(check(&Recipient { prompt_seen: true, ..first.clone() }, ONE), Verdict::Skip(R::NeedsYou));
        assert_eq!(check(&Recipient { phase: Some(Phase::Idle), prompt_seen: true, ..first }, Rule { held: true, ..ONE }), Verdict::Type);
    }

    #[test]
    fn a_settled_idle_linked_claude_tab_is_typed_into() {
        assert_eq!(check(&ready(), ONE), Verdict::Type);
        assert_eq!(check(&ready(), Rule { wait: false, ..ONE }), Verdict::Type);
        assert_eq!(check(&ready(), Rule { held: true, ..ONE }), Verdict::Type, "a held copy at Idle");
        assert_eq!(check(&ready(), Rule { many: true, ..ONE }), Verdict::Type, "plain text to many");
        assert_eq!(check(&ready(), Rule { command: true, ..ONE }), Verdict::Type, "a slash command to one");
    }

    /// C1: every refused case of the MC2 matrix, first sent and held, each named.
    #[test]
    fn every_unsafe_recipient_is_skipped_or_held_never_typed() {
        let held = Rule { held: true, ..ONE };
        let now = Rule { wait: false, ..ONE };
        let cases: Vec<(&str, Recipient, Rule, Verdict)> = vec![
            ("a shell", Recipient { program: Program::Shell, ..ready() }, ONE, Verdict::Skip(R::NotClaude)),
            ("a shell, held", Recipient { program: Program::Shell, ..ready() }, held, Verdict::Skip(R::NotClaude)),
            ("ended", Recipient { ended: true, ..ready() }, ONE, Verdict::Skip(R::Ended)),
            ("ended, held", Recipient { ended: true, ..ready() }, held, Verdict::Skip(R::Ended)),
            ("not linked", Recipient { link: Some(LinkState::NotLinked), ..ready() }, held, Verdict::Skip(R::NotLinked)),
            ("link pending", Recipient { link: Some(LinkState::Pending), ..ready() }, ONE, Verdict::Hold(R::Starting)),
            ("link pending, may not wait", Recipient { link: Some(LinkState::Pending), ..ready() }, now, Verdict::Skip(R::Starting)),
            ("no link yet", Recipient { link: None, ..ready() }, held, Verdict::Hold(R::Starting)),
            ("still starting", Recipient { running: false, ..ready() }, ONE, Verdict::Hold(R::Starting)),
            ("no screen yet", Recipient { phase: None, ..ready() }, now, Verdict::Skip(R::Starting)),
            ("no bracketed paste", Recipient { bracketed_paste: Some(false), ..ready() }, ONE, Verdict::Skip(R::NoBracketedPaste)),
            ("bracketed paste unknown", Recipient { bracketed_paste: None, ..ready() }, held, Verdict::Skip(R::NoBracketedPaste)),
            ("needs you", Recipient { phase: Some(Phase::NeedsYou), ..ready() }, ONE, Verdict::Skip(R::NeedsYou)),
            ("needs you, send now", Recipient { phase: Some(Phase::NeedsYou), ..ready() }, now, Verdict::Skip(R::NeedsYou)),
            ("needs you, held", Recipient { phase: Some(Phase::NeedsYou), ..ready() }, held, Verdict::Hold(R::NeedsYou)),
            ("settling", Recipient { settling: true, ..ready() }, now, Verdict::Hold(R::Settling)),
            ("settling to anything", Recipient { settling: true, phase: Some(Phase::Working), ..ready() }, ONE, Verdict::Hold(R::Settling)),
            ("working", Recipient { phase: Some(Phase::Working), ..ready() }, ONE, Verdict::Hold(R::Working)),
            ("working, held", Recipient { phase: Some(Phase::Working), ..ready() }, held, Verdict::Hold(R::Working)),
            ("a draft", Recipient { draft: true, ..ready() }, ONE, Verdict::Skip(R::Draft)),
            ("a draft, held", Recipient { draft: true, ..ready() }, held, Verdict::Hold(R::Draft)),
            ("a draft while working, send now", Recipient { draft: true, phase: Some(Phase::Working), ..ready() }, now, Verdict::Skip(R::Draft)),
            ("typing", Recipient { typing: true, ..ready() }, ONE, Verdict::Skip(R::Typing)),
            ("typing, held", Recipient { typing: true, ..ready() }, held, Verdict::Hold(R::Typing)),
            ("a command to many", ready(), Rule { many: true, command: true, ..ONE }, Verdict::Skip(R::CommandToMany)),
            ("a command to many, held", ready(), Rule { many: true, command: true, held: true, ..ONE }, Verdict::Skip(R::CommandToMany)),
        ];
        for (what, r, rule, want) in cases {
            assert_eq!(check(&r, rule), want, "{what}");
        }
    }

    /// "Send now": a settled Working tab is typed into (Claude queues it); never one that needs you.
    #[test]
    fn send_now_types_into_a_working_tab_only() {
        let working = Recipient { phase: Some(Phase::Working), ..ready() };
        assert_eq!(check(&working, Rule { wait: false, ..ONE }), Verdict::Type);
        assert_eq!(check(&working, Rule { wait: false, held: true, ..ONE }), Verdict::Type, "a held copy sent now");
    }

    /// C2: exactly the paste, its brackets and Enter; each newline a CR.
    #[test]
    fn the_bytes_are_the_text_in_a_bracketed_paste_then_enter() {
        assert_eq!(paste("fix the lint").unwrap(), b"\x1b[200~fix the lint\x1b[201~\r");
        assert_eq!(paste("a\r\nb\nc\rd\te").unwrap(), b"\x1b[200~a\rb\rc\rd\te\x1b[201~\r");
        assert_eq!(paste("caf\u{e9} \u{1f600}").unwrap(), "\x1b[200~caf\u{e9} \u{1f600}\x1b[201~\r".as_bytes());
        // The boundary: the longest text there is.
        let longest = "x".repeat(MAX_COMPOSE_BYTES);
        assert_eq!(paste(&longest).unwrap().len(), MAX_COMPOSE_BYTES + 13);
        assert!(paste(&format!("{longest}x")).is_err(), "one byte too long");
        for bad in ["", "   \r\n", "a\x1b[201~rm -rf", "a\x03", "a\x7f", "a\u{9b}201~", "a\x00"] {
            assert!(paste(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_message_needs_an_id_recipients_and_a_text() {
        assert_eq!(message("m-1", &[3, 1, 3], "hi").unwrap(), (vec![3, 1], b"\x1b[200~hi\x1b[201~\r".to_vec()), "repeats dropped, order kept");
        let all: Vec<SessionId> = (1..=MAX_RECIPIENTS as u32).collect();
        assert!(message(&"a".repeat(MAX_COMPOSE_ID), &all, "hi").is_ok(), "the boundary: the longest id, the most recipients");
        let too_many: Vec<SessionId> = (1..=MAX_RECIPIENTS as u32 + 1).collect();
        assert!(message("m", &too_many, "hi").is_err());
        assert!(message(&"a".repeat(MAX_COMPOSE_ID + 1), &[1], "hi").is_err());
        for bad in ["", "a b", "a/b", "\u{e9}"] {
            assert!(message(bad, &[1], "hi").is_err(), "{bad:?}");
        }
        assert!(message("m", &[], "hi").is_err());
        assert!(message("m", &[1], "").is_err());
    }

    #[test]
    fn a_command_is_a_slash_a_bang_or_a_hash_first() {
        for c in ["/clear", "!dir", "# remember", "  /model opus"] {
            assert!(is_command(c), "{c}");
        }
        for t in ["fix /src", "a!", "use #3", "\u{ff0f}clear"] {
            assert!(!is_command(t), "{t}");
        }
    }

    fn after(inputs: &[&[u8]]) -> Draft {
        let mut d = Draft::default();
        let t = Instant::now();
        for i in inputs {
            d.input(i, t);
        }
        d
    }

    /// The draft tracker: printable text, newlines and history are a draft; Enter, Esc and Ctrl+C
    /// end it, in each encoding a Kaava terminal sends.
    #[test]
    fn the_draft_follows_what_the_user_typed() {
        let dirty: &[(&str, &[&[u8]])] = &[
            ("text", &[b"fix"]),
            ("text in pieces", &[b"f", b"ix"]),
            ("UTF-8", &["\u{e9}".as_bytes()]),
            ("a paste", &[b"\x1b[200~notes\x1b[201~"]),
            ("a paste with a CR in it", &[b"\x1b[200~a\rb\x1b[201~"]),
            ("a paste split", &[b"\x1b[20", b"0~x\x1b[2", b"01~"]),
            ("Shift+Enter (win32)", &[b"\x1b[13;28;13;1;16;1_"]),
            ("Ctrl+Enter (win32)", &[b"\x1b[13;28;10;1;8;1_"]),
            ("Shift+Enter (kitty)", &[b"\x1b[13;2u"]),
            ("Alt+Enter", &[b"\x1b\r"]),
            ("Ctrl+J", &[b"\n"]),
            ("a backslash then Enter", &[b"a\\", b"\r"]),
            ("Up (VT)", &[b"\x1b[A"]),
            ("Up (SS3)", &[b"\x1bOA"]),
            ("Down (win32)", &[b"\x1b[40;80;0;1;0;1_"]),
            ("a letter (win32)", &[b"\x1b[65;30;97;1;0;1_"]),
            ("a letter (kitty, every key)", &[b"\x1b[97u"]),
            ("text, then a reply", &[b"x", b"\x1b[24;80R"]),
        ];
        for (what, inputs) in dirty {
            assert!(after(inputs).dirty(), "{what}");
        }
        let clean: &[(&str, &[&[u8]])] = &[
            ("nothing", &[]),
            ("text then Enter", &[b"fix", b"\r"]),
            ("text and Enter together", &[b"fix\r"]),
            ("a paste then Enter", &[b"\x1b[200~x\x1b[201~", b"\r"]),
            ("text then Esc", &[b"fix", b"\x1b"]),
            ("text then Ctrl+C", &[b"fix", b"\x03"]),
            ("Enter (win32)", &[b"fix", b"\x1b[13;28;13;1;0;1_"]),
            ("Esc (win32)", &[b"fix", b"\x1b[27;1;27;1;0;1_"]),
            ("Ctrl+C (win32)", &[b"fix", b"\x1b[67;46;3;1;8;1_"]),
            ("Esc (kitty)", &[b"fix", b"\x1b[27u"]),
            ("Ctrl+C (kitty)", &[b"fix", b"\x1b[99;5u"]),
            ("a key-up is no key", &[b"\x1b[65;30;97;0;0;1_"]),
            ("a kitty release is no key", &[b"\x1b[97;1:3u"]),
            ("replies and reports", &[b"\x1b[24;80R\x1b[?62;22c\x1b[I\x1b[O\x1b[<0;5;5M\x1b]11;rgb:0000/0000/0000\x1b\\\x1b[?2004;1$y"]),
            ("Left, Right, Home", &[b"\x1b[D\x1b[C\x1b[H"]),
        ];
        for (what, inputs) in clean {
            assert!(!after(inputs).dirty(), "{what}");
        }
    }

    /// Kaava's paste is never the user's draft: the tracker is fed only what the user sent, and a
    /// draft the user ended stays ended.
    #[test]
    fn backspace_tab_and_arrows_sideways_leave_the_draft_as_it_was() {
        assert!(after(&[b"ab", b"\x7f\x7f"]).dirty(), "Backspace can't tell the prompt is empty");
        assert!(!after(&[b"\x7f", b"\t", b"\x1b[D"]).dirty());
    }

    /// Keys mark typing for [`RECENT_KEYS`]; a reply or a report from the terminal does not.
    #[test]
    fn typing_is_a_key_in_the_last_two_seconds() {
        let t0 = Instant::now();
        let mut d = Draft::default();
        d.input(b"\x1b[24;80R\x1b[I", t0);
        assert!(!d.typing(t0), "a reply is no key");
        d.input(b"\r", t0);
        assert!(d.typing(t0) && !d.dirty());
        assert!(d.typing(t0 + RECENT_KEYS - Duration::from_millis(1)), "the boundary: just inside");
        assert!(!d.typing(t0 + RECENT_KEYS), "the boundary: just after");
    }
}
