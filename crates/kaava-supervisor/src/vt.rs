//! What the supervisor reads in a session's output: the kitty keyboard protocol's flag stack, and
//! the terminal queries it answers while no client is attached.
//!
//! # Kitty keyboard flags
//!
//! Under the bundled OpenConsole (ConPTY mode), the console host does nothing with the kitty
//! keyboard protocol: it passes the app's `CSI = f ; m u`, `CSI > f u`, `CSI < n u` and `CSI ? u`
//! through to the terminal (microsoft/terminal `AdaptDispatch::*KittyKeyboardProtocol` return early
//! `if (_api.IsConPTY())`), and Windows Terminal's own `TerminalInput` keeps the flags. Kaava's
//! terminal is split between the supervisor and a client that comes and goes, so the supervisor
//! keeps them ([`KittyFlags`], a port of `TerminalInput`'s stack: main and alternate screen stacks
//! of at most [`KITTY_STACK_MAX`] entries, the alternate one emptied when the app leaves the
//! alternate screen, both emptied by RIS) and tells each client the current flags.
//!
//! Windows Terminal switches stacks on mode 1049 only (the only alternate screen mode it has);
//! xterm.js also switches screens on 47 and 1047, so all three switch stacks here.
//!
//! # Queries
//!
//! Under OpenConsole the console host no longer answers DA1, DECRQM or CPR itself: the terminal
//! must. [`Scanner`] reports DA1 (`CSI c` / `CSI 0 c`), kitty's `CSI ? u`, DECRQM (`CSI Ps $ p`,
//! `CSI ? Ps $ p`), CPR (`CSI 6 n`, `CSI ? 6 n`) and DSR 5 (`CSI 5 n`); `session` decides who
//! answers each (see `Session::deliver`). The live answerer is the client's xterm.js, so a query
//! is what xterm.js 6.0.0's parser takes for one, and the supervisor's [`reply`] is exactly the
//! reply xterm.js sends (`fixtures/xterm-replies.json`, recorded from xterm.js by
//! `apps/desktop/scripts/dump-replies.mjs`): the 8-bit forms count (a C1 CSI, U+009B, as UTF-8),
//! a sub-parameter does not make a query another sequence, and only the first parameter is read.
//! CPR and DECRQM come from the session's [`Engine`] at the query's point in the stream, with the
//! few modes the engine does not keep as xterm.js does tracked here ([`XtermModes`]).
//!
//! The scanner is a small VT parser for exactly these sequences: it follows CSI sequences, skips
//! OSC, DCS, SOS, PM and APC strings (so an `ESC [` inside a title is not read as a sequence), and
//! keeps its state across chunks, so a sequence split between two reads is still seen once, at
//! the byte that completes it.
//!
//! # Signals
//!
//! It also keeps what the output says about the session ([`OutputSignals`], read with
//! [`Scanner::signals`]; the `signals` stream of docs/plans/2026-11-24-kaava-look.md, Task 13):
//! the title (OSC 0 and OSC 2), the cursor's visibility (DECTCEM `?25`, shown again by RIS and
//! DECSTR, as in xterm.js), OSC 9;4 progress, and a count of bells (BEL outside a string) and
//! notifications (OSC 9 with text, OSC 777 `notify`, OSC 99). An OSC ends as in xterm.js: at BEL,
//! ST or ESC (CAN and SUB abort it). These are state, not [`VtEvent`]s: the session reads them
//! after each chunk, and settles them over time (`crate::session`). The kitty sequences keep WT's reading (no sub-parameters, values
//! clamped to WT's maximum), since their flags follow WT's semantics.
use alacritty_terminal::term::TermMode;

use crate::engine::Engine;

/// Most entries in each kitty flag stack; a push onto a full stack drops the oldest
/// (microsoft/terminal `TerminalInput::KittyStackMaxSize`).
pub const KITTY_STACK_MAX: usize = 8;
/// The kitty flags a terminal can report: disambiguate (1), event types (2), alternate keys (4),
/// all keys as escape codes (8), associated text (16).
pub const KITTY_ALL: u8 = 31;
/// WT's parser clamps every numeric parameter to this (`MAX_PARAMETER_VALUE`): the kitty sequences.
const MAX_PARAM: u32 = 32767;
/// xterm.js's parser clamps them to this (`Params` `MAX_VALUE`): the queries.
const XTERM_MAX_PARAM: u32 = 0x7fff_ffff;
/// Parameters past this many are ignored (WT keeps 32; nothing here needs more than two).
const MAX_PARAMS: usize = 16;
/// Bytes of an OSC's text kept (after its number): a title is cut there, at a whole character.
pub const OSC_MAX: usize = 1024;

/// What the output has said about the session so far (see the module docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputSignals {
    /// The last title set (OSC 0 or OSC 2); `None` until the program sets one.
    pub title: Option<String>,
    /// DECTCEM: the cursor is hidden.
    pub cursor_hidden: bool,
    /// The last OSC 9;4: state (0-4) and value (0-100).
    pub progress: Option<(u8, u8)>,
    /// What an agent CLI says it is doing itself (OSC 7501: Codex, Grok), until it clears it.
    pub agent: Option<kaava_ipc::AgentReport>,
    /// Bells and notifications so far.
    pub bells: u64,
}

/// An OSC being read: its number, then (once the number says it may set a signal) its text.
#[derive(Debug, Default)]
struct Osc {
    num: u32,
    digits: bool,
    /// The number has been read (a `;` came).
    id: Option<u32>,
    data: Vec<u8>,
}

/// The OSC numbers that set a signal (8: a hyperlink, looked at only for Remote Control's link).
fn sets_signal(id: u32) -> bool {
    matches!(id, 0 | 2 | 8 | 9 | 99 | 133 | 633 | 777 | 7501)
}

/// The support query's answer (the program status protocol, revision 0.4): the terminal reads OSC 7501.
/// Grok reports itself only where it gets one. With its lists, so that it is no query itself where a program
/// echoes it back.
pub const STATUS_REPLY: &[u8] = b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
/// The most of an OSC 7501 (a message of the program's may stand before what is read), and of its records.
const STATUS_MAX: usize = 4096;
const RECORDS_MAX: usize = 64;

/// What programs say of themselves with OSC 7501, by the program status protocol
/// (`state=<s>[:app=<a>][:kind=<k>][:id=<path>]…`): one record per `id`, none for the program itself, the
/// others its parts (a question before it starts, a subagent). Free text (`title`, `msg`) is not kept.
#[derive(Debug, Default)]
struct Records(Vec<Record>);

#[derive(Debug)]
struct Record {
    /// Empty: the program itself.
    id: String,
    app: Option<String>,
    state: String,
    kind: Option<String>,
}

/// `id` is `of` or stands beneath it (everything stands beneath the program itself).
fn beneath(id: &str, of: &str) -> bool {
    of.is_empty() || id == of || id.strip_prefix(of).is_some_and(|r| r.starts_with('/'))
}

impl Records {
    /// Takes one report in; what the protocol does not allow changes nothing.
    fn take(&mut self, data: &[u8]) {
        let Ok(text) = std::str::from_utf8(data) else { return };
        let word = |v: &str| !v.is_empty() && v.len() <= 32 && v.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.+-".contains(&c));
        let (mut state, mut app, mut kind, mut id) = (None, None, None, "");
        for (key, value) in text.split(':').filter_map(|p| p.split_once('=')) {
            match key.trim() {
                "state" => state = Some(value.trim()),
                "app" => app = Some(value.trim()).filter(|v| word(v)),
                "kind" => kind = Some(value.trim()).filter(|v| word(v)),
                "id" => id = value.trim(),
                _ => {}
            }
        }
        if !id.is_empty() && (id.len() > 128 || id.split('/').count() > 8 || !id.split('/').all(word)) {
            return;
        }
        // Every report of a program names it: one that does not says nothing certain.
        if id.is_empty() && app.is_none() && state != Some("clear") {
            return;
        }
        match state {
            Some("clear") => self.0.retain(|r| !beneath(&r.id, id)),
            Some(state @ ("idle" | "working" | "done" | "blocked" | "error")) => {
                self.0.retain(|r| r.id != id);
                if self.0.len() >= RECORDS_MAX {
                    self.0.remove(0);
                }
                self.0.push(Record { id: id.to_owned(), app: app.map(str::to_owned), state: state.to_owned(), kind: kind.filter(|_| state == "blocked").map(str::to_owned) });
            }
            _ => {}
        }
    }

    /// The app of `r`: its own, or its nearest ancestor's.
    fn app(&self, r: &Record) -> Option<&str> {
        let above = self.0.iter().filter(|a| a.app.is_some() && beneath(&r.id, &a.id)).max_by_key(|a| a.id.len());
        above?.app.as_deref()
    }

    /// What the program is doing: what waits for its user first, whichever part of it that is, then what it
    /// says of itself, then its newest part.
    fn now(&self) -> Option<kaava_ipc::AgentReport> {
        let known = |r: &&Record| self.app(r).is_some();
        let r = self.0.iter().rev().filter(known).find(|r| r.state == "blocked").or_else(|| self.0.iter().filter(known).find(|r| r.id.is_empty())).or_else(|| self.0.iter().rev().find(known))?;
        Some(kaava_ipc::AgentReport { app: self.app(r)?.to_owned(), state: r.state.clone(), kind: r.kind.clone() })
    }
}

/// What a shell's prompt hook says (FinalTerm's OSC 133, VS Code's 633;E, Windows Terminal's 9;9):
/// [`crate::shell_cmds`] keeps the commands between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellMark {
    /// 133;A: a prompt starts.
    Prompt,
    /// 633;E: the command line about to run.
    Line(String),
    /// 9;9: the shell's folder.
    Folder(String),
    /// 133;C: a command runs.
    Run,
    /// 133;D: it finished, with its code if one was given.
    Done(Option<i32>),
}

/// An OSC 133, 633 or 9 as a [`ShellMark`].
fn shell_mark(id: u32, data: &[u8]) -> Option<ShellMark> {
    // One cut at the cap is not whole.
    let text = std::str::from_utf8(data).ok().filter(|t| t.len() < OSC_MAX)?;
    let mut parts = text.split(';');
    match (id, parts.next()?) {
        (133, "A") => Some(ShellMark::Prompt),
        (133, "C") => Some(ShellMark::Run),
        (133, "D") => Some(ShellMark::Done(parts.next().and_then(|c| c.trim().parse().ok()))),
        (633, "E") => Some(unescaped(parts.next()?)).filter(|l| !l.trim().is_empty()).map(ShellMark::Line),
        (9, "9") => Some(text[2..].trim_matches('"').to_owned()).filter(|f| !f.is_empty()).map(ShellMark::Folder),
        _ => None,
    }
}

/// VS Code's escapes in 633;E: `\\` is a backslash, `\\xAB` an ASCII character; controls are left out.
fn unescaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix('\\') {
            out.push('\\');
            rest = r;
        } else if let Some(v) = rest.strip_prefix('x').and_then(|r| r.get(..2)).and_then(|h| u8::from_str_radix(h, 16).ok()).filter(u8::is_ascii) {
            out.push(v as char);
            rest = &rest[3..];
        } else {
            out.push('\\');
        }
    }
    out.push_str(rest);
    out.retain(|c| !c.is_control());
    out
}

/// A terminal query the supervisor may have to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query {
    /// DA1, `CSI c` or `CSI 0 c` (xterm.js: any first parameter 0).
    PrimaryDeviceAttributes,
    /// `CSI ? u`: the current kitty flags.
    KittyFlags,
    /// DECRQM: `CSI Ps $ p` (ANSI mode, `private == false`) or `CSI ? Ps $ p` (DEC private mode).
    Mode { private: bool, mode: u32 },
    /// CPR, `CSI 6 n` (DSR 6), or DECXCPR, `CSI ? 6 n` (`private`).
    CursorPosition { private: bool },
    /// DSR 5, `CSI 5 n`: the terminal's status.
    Status,
}

/// How `CSI = flags ; mode u` changes the current kitty flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KittyMode {
    Replace,
    Set,
    Reset,
}

/// What [`Scanner::scan`] reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtEvent {
    Query(Query),
    KittyPush(u8),
    KittyPop(usize),
    /// `CSI = flags ; mode u`; `None`: a mode WT has no case for (it changes no flags).
    KittySet(u8, Option<KittyMode>),
    /// `CSI ? 1049/1047/47 h` (true) or `l`.
    AltScreen(bool),
    /// RIS, `ESC c`.
    HardReset,
    /// DECSTR, `CSI ! p`.
    SoftReset,
    /// `CSI ? Pm h` (true) or `l` for one of the modes [`XtermModes`] keeps.
    PrivateMode(u16, bool),
    /// ConPTY's win32-input-mode, `CSI ? 9001 h` (true) or `l`: carried by a snapshot.
    Win32Input(bool),
}

/// The DEC private modes [`Scanner`] reports as [`VtEvent::PrivateMode`]: those [`XtermModes`]
/// keeps.
const TRACKED_MODES: [u32; 8] = [9, 12, 1000, 1002, 1003, 1006, 1016, 2026];

/// The kitty keyboard flag stacks of one session (microsoft/terminal `TerminalInput`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KittyFlags {
    main: Stack,
    alt: Stack,
    in_alt: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Stack {
    flags: [u8; KITTY_STACK_MAX],
    len: usize,
}

impl KittyFlags {
    /// The flags in effect: the top of the active screen's stack, 0 when it is empty.
    pub fn current(&self) -> u8 {
        let s = if self.in_alt { &self.alt } else { &self.main };
        if s.len == 0 { 0 } else { s.flags[s.len - 1] }
    }

    fn active(&mut self) -> &mut Stack {
        if self.in_alt { &mut self.alt } else { &mut self.main }
    }

    /// Applies one event; returns whether [`Self::current`] changed. Queries change nothing.
    pub fn apply(&mut self, ev: VtEvent) -> bool {
        let before = self.current();
        match ev {
            VtEvent::KittyPush(flags) => {
                let s = self.active();
                if s.len >= KITTY_STACK_MAX {
                    s.flags.copy_within(1.., 0);
                    s.len -= 1;
                }
                s.flags[s.len] = flags & KITTY_ALL;
                s.len += 1;
            }
            VtEvent::KittyPop(n) => {
                let s = self.active();
                s.len -= n.min(s.len);
            }
            VtEvent::KittySet(flags, mode) => {
                // WT makes the entry first, whatever the mode (terminalInput.cpp).
                let s = self.active();
                if s.len == 0 {
                    s.flags[0] = 0;
                    s.len = 1;
                }
                let (flags, top) = (flags & KITTY_ALL, &mut s.flags[s.len - 1]);
                match mode {
                    Some(KittyMode::Replace) => *top = flags,
                    Some(KittyMode::Set) => *top |= flags,
                    Some(KittyMode::Reset) => *top &= !flags,
                    None => {}
                }
            }
            VtEvent::AltScreen(true) => self.in_alt = true,
            VtEvent::AltScreen(false) => {
                if self.in_alt {
                    self.in_alt = false;
                    self.alt.len = 0;
                }
            }
            // WT's HardReset: back to the main screen, then `ResetInputModes` empties both stacks.
            VtEvent::HardReset => *self = Self::default(),
            VtEvent::Query(_) | VtEvent::SoftReset | VtEvent::PrivateMode(..) | VtEvent::Win32Input(_) => {}
        }
        self.current() != before
    }
}

/// Where the scanner is between bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    /// After an escape's intermediate byte (`ESC ( B`): the next byte ends it.
    EscapeIntermediate,
    Csi,
    /// Inside a CSI sequence that is none of those looked for: consumed up to its final byte.
    CsiIgnore,
    /// OSC, DCS, SOS, PM or APC: up to BEL or ST.
    String,
    /// ESC inside a string: `\` ends it (ST); anything else ends it and starts a new escape.
    StringEscape,
}

const ESC: u8 = 0x1b;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const BEL: u8 = 0x07;

/// Finds the sequences [`VtEvent`] describes in a stream of output chunks.
#[derive(Debug, Default)]
pub struct Scanner {
    state: State,
    /// The CSI sequence being read: its private prefix, intermediate and parameters.
    prefix: Option<u8>,
    intermediate: Option<u8>,
    params: [u32; MAX_PARAMS],
    present: [bool; MAX_PARAMS],
    /// Index of the parameter being read (may run past `MAX_PARAMS`: those are ignored).
    param: usize,
    /// Whether any byte was read since `ESC [` (a prefix is only one at the start).
    started: bool,
    /// A sub-parameter (`:`) was read: xterm.js takes the sequence as usual (its parameters are
    /// still read), WT's kitty sequences would not be these.
    sub: bool,
    /// Reading a sub-parameter's digits (until the next `;`): they are not the parameter's.
    in_sub: bool,
    /// Reads C1 controls too ([`Scanner::with_c1`]).
    c1: bool,
    /// With `c1`: the last byte was 0xC2, the lead byte of U+0080–U+00BF.
    lead: bool,
    /// The OSC being read, while it may set a signal.
    osc: Option<Osc>,
    signals: OutputSignals,
    /// The last OSC 8 hyperlink of Remote Control's shape since it was taken
    /// ([`Scanner::take_remote_link`]; the phone companion plan, CP13).
    remote_link: Option<String>,
    /// OSC 7501: what was reported, and whether it was asked for ([`Scanner::take_status_asked`]).
    records: Records,
    status_asked: bool,
    /// The prompt hook's word, just read; then all of them since they were taken, each at the offset
    /// past it in its chunk ([`Scanner::take_shell_marks`]).
    shell: Option<ShellMark>,
    shell_marks: Vec<(usize, ShellMark)>,
}

/// UTF-8's lead byte of U+0080–U+00BF: the C1 controls are `C2 80` to `C2 9F`.
const C1_LEAD: u8 = 0xc2;

impl Scanner {
    /// A scanner that also reads the C1 controls (U+0080–U+009F, UTF-8 encoded) as xterm.js's
    /// parser reads them, anywhere: CSI (U+009B), OSC (U+009D), DCS (U+0090), SOS, PM and APC
    /// (U+0098, U+009E, U+009F) start a sequence or string, ST (U+009C) and the others end one.
    /// Other characters of U+0080–U+00BF (`©` is `C2 A9`) are text. For checking what is about to
    /// be drawn in xterm.js (a snapshot). The session's scanner keeps to the 7-bit forms: its
    /// replies follow Windows Terminal's, whose parser takes C1 characters as text unless an
    /// application turns C1 parsing on.
    pub fn with_c1() -> Self {
        Self { c1: true, ..Self::default() }
    }

    /// Feeds one chunk; `on` gets each event with the offset in `bytes` just past the byte that
    /// completed its sequence. A sequence split across chunks is reported once, in the chunk that
    /// completes it.
    pub fn scan(&mut self, bytes: &[u8], mut on: impl FnMut(usize, VtEvent)) {
        let mut i = 0;
        while i < bytes.len() {
            if self.state == State::Ground && !self.lead {
                // Text is most of any output: skip straight to the next escape.
                let next = if self.c1 { memchr::memchr3(ESC, C1_LEAD, BEL, &bytes[i..]) } else { memchr::memchr2(ESC, BEL, &bytes[i..]) };
                match next {
                    Some(at) => i += at,
                    None => return,
                }
            }
            let b = bytes[i];
            i += 1;
            self.byte(b, |ev| on(i, ev));
            if let Some(m) = self.shell.take() {
                self.shell_marks.push((i, m));
            }
        }
    }

    /// True when no sequence is half read: a chunk with no ESC in it then holds no event at all
    /// (nor, with no BEL either, any signal).
    pub fn is_idle(&self) -> bool {
        self.state == State::Ground && !self.lead
    }

    /// What the output scanned so far says about the session (see the module docs).
    pub fn signals(&self) -> &OutputSignals {
        &self.signals
    }

    /// The last OSC 8 link of Remote Control's shape seen since the last call
    /// ([`kaava_ipc::bridge::remote_link_matches`]); any other link is never kept.
    pub fn take_remote_link(&mut self) -> Option<String> {
        self.remote_link.take()
    }

    /// A program asked since the last call whether OSC 7501 is read here: [`STATUS_REPLY`] is owed.
    pub fn take_status_asked(&mut self) -> bool {
        std::mem::take(&mut self.status_asked)
    }

    /// What the shell's prompt hook said in the chunk just scanned.
    pub fn take_shell_marks(&mut self) -> Vec<(usize, ShellMark)> {
        std::mem::take(&mut self.shell_marks)
    }

    /// Bytes of the OSC being read that are kept (a test of the cap).
    #[cfg(test)]
    fn osc_buffered(&self) -> usize {
        self.osc.as_ref().map_or(0, |o| o.data.len())
    }

    /// One byte of an OSC's text: its number first; past it, the text, if the number may set a
    /// signal (xterm.js leaves out the C0 controls it ignores there).
    fn osc_put(&mut self, b: u8) {
        let Some(osc) = &mut self.osc else { return };
        match (osc.id, b) {
            (None, b'0'..=b'9') => {
                osc.num = osc.num.saturating_mul(10).saturating_add(u32::from(b - b'0'));
                osc.digits = true;
            }
            (None, b';') if osc.digits && sets_signal(osc.num) => osc.id = Some(osc.num),
            // Another number, or no number (xterm.js aborts an OSC whose number is not one).
            (None, _) => self.osc = None,
            (Some(_), 0x00..=0x1f) => {}
            (Some(id), _) if osc.data.len() < (if id == 7501 { STATUS_MAX } else { OSC_MAX }) => osc.data.push(b),
            (Some(_), _) => {}
        }
    }

    /// The OSC ended (BEL, ST or ESC): what it says.
    fn end_osc(&mut self) {
        let Some(osc) = self.osc.take() else { return };
        let id = match osc.id {
            Some(id) => id,
            // `OSC 2` with no `;`: an empty text.
            None if osc.digits && sets_signal(osc.num) => osc.num,
            None => return,
        };
        let data = &osc.data[..];
        self.shell = shell_mark(id, data);
        match id {
            0 | 2 => {
                // Whole characters only (a cut at the cap can fall inside one).
                let end = match std::str::from_utf8(data) {
                    Err(e) if e.error_len().is_none() => e.valid_up_to(),
                    _ => data.len(),
                };
                self.signals.title = Some(String::from_utf8_lossy(&data[..end]).into_owned());
            }
            9 => {
                if let Some(rest) = data.strip_prefix(b"4;") {
                    let mut parts = rest.split(|&c| c == b';');
                    let num = |p: Option<&[u8]>| -> Option<u32> {
                        match p {
                            None | Some(b"") => Some(0),
                            Some(p) => std::str::from_utf8(p).ok()?.parse::<u32>().ok(),
                        }
                    };
                    if let (Some(state @ 0..=4), Some(value)) = (num(parts.next()), num(parts.next())) {
                        self.signals.progress = Some((state as u8, value.min(100) as u8));
                    }
                } else {
                    // ConEmu's numbered commands (`9;9;<dir>`, the working directory many Windows
                    // prompts send) are no notification; text is (iTerm2's).
                    let digits = data.iter().take_while(|c| c.is_ascii_digit()).count();
                    let command = digits > 0 && matches!(data.get(digits), None | Some(b';'));
                    if !command {
                        self.signals.bells += 1;
                    }
                }
            }
            // `OSC 8 ; params ; URI`: one string check per link. A text cut at OSC_MAX is no link.
            8 => {
                if data.len() < OSC_MAX
                    && let Some(p) = data.iter().position(|&c| c == b';')
                    && let Ok(uri) = std::str::from_utf8(&data[p + 1..])
                    && kaava_ipc::bridge::remote_link_matches(uri)
                {
                    self.remote_link = Some(uri.to_owned());
                }
            }
            99 => self.signals.bells += 1,
            777 if data.starts_with(b"notify;") => self.signals.bells += 1,
            7501 => {
                if data == b"?" {
                    self.status_asked = true;
                } else if data.len() < STATUS_MAX {
                    self.records.take(data);
                    self.signals.agent = self.records.now();
                }
            }
            _ => {}
        }
    }

    fn byte(&mut self, b: u8, mut on: impl FnMut(VtEvent)) {
        if self.c1 {
            if std::mem::take(&mut self.lead) {
                if (0x80..=0x9f).contains(&b) {
                    self.c1_control(b);
                    return;
                }
                // A character of U+00A0–U+00BF, or a stray lead byte: as without C1.
                self.byte7(C1_LEAD, &mut on);
            }
            if b == C1_LEAD {
                self.lead = true;
                return;
            }
        }
        self.byte7(b, on);
    }

    /// xterm.js's "anywhere" transitions for the C1 controls (`EscapeSequenceParser.ts`).
    fn c1_control(&mut self, c: u8) {
        if self.state == State::String {
            // ST ends an OSC; any other C1 control aborts it.
            if c == 0x9c {
                self.end_osc();
            }
            self.osc = None;
        }
        match c {
            0x9b => self.enter_csi(),
            0x9d => {
                self.state = State::String;
                self.osc = Some(Osc::default());
            }
            0x90 | 0x98 | 0x9e | 0x9f => self.state = State::String,
            // ST, and the C1 controls xterm.js executes: back to text.
            _ => self.state = State::Ground,
        }
    }

    fn enter_csi(&mut self) {
        self.state = State::Csi;
        self.prefix = None;
        self.intermediate = None;
        self.params = [0; MAX_PARAMS];
        self.present = [false; MAX_PARAMS];
        self.param = 0;
        self.started = false;
        self.sub = false;
        self.in_sub = false;
    }

    fn byte7(&mut self, b: u8, on: impl FnMut(VtEvent)) {
        // Strings end at BEL or ST; anywhere else ESC starts a new escape, CAN and SUB abort, and
        // other C0 controls are executed without ending the sequence (VT500 parser).
        match (self.state, b) {
            // xterm.js ends an OSC at ESC (then reads the escape), BEL or ST; CAN and SUB abort it.
            (State::String, ESC) => {
                self.end_osc();
                self.state = State::StringEscape;
            }
            (State::String, BEL) => {
                self.end_osc();
                self.state = State::Ground;
            }
            (State::String, CAN | SUB) => {
                self.osc = None;
                self.state = State::Ground;
            }
            (State::String, _) => self.osc_put(b),
            (State::StringEscape, b'\\') => self.state = State::Ground,
            // The escape after the string: a C0 control there is executed, as in any escape.
            (State::StringEscape, BEL) => {
                self.state = State::Escape;
                self.signals.bells += 1;
            }
            (State::StringEscape, _) => {
                self.state = State::Escape;
                self.escape_byte(b, on);
            }
            (_, ESC) => self.state = State::Escape,
            (_, CAN | SUB) => self.state = State::Ground,
            // Outside a string, BEL is executed wherever it is (in a sequence too): a bell.
            (_, BEL) => self.signals.bells += 1,
            (_, 0x00..=0x1f) => {}
            (State::Escape, _) => self.escape_byte(b, on),
            (State::EscapeIntermediate, 0x20..=0x2f) => {}
            (State::EscapeIntermediate, _) => self.state = State::Ground,
            (State::Csi, _) => self.csi_byte(b, on),
            (State::CsiIgnore, 0x40..=0x7e) => self.state = State::Ground,
            (State::CsiIgnore | State::Ground, _) => {}
        }
    }

    fn escape_byte(&mut self, b: u8, mut on: impl FnMut(VtEvent)) {
        match b {
            ESC => {}
            b'[' => self.enter_csi(),
            b']' => {
                self.state = State::String;
                self.osc = Some(Osc::default());
            }
            b'P' | b'X' | b'^' | b'_' => {
                self.state = State::String;
                self.osc = None;
            }
            b'c' => {
                self.state = State::Ground;
                self.signals.cursor_hidden = false;
                (self.records, self.signals.agent) = (Records::default(), None);
                on(VtEvent::HardReset);
            }
            0x20..=0x2f => self.state = State::EscapeIntermediate,
            _ => self.state = State::Ground,
        }
    }

    fn csi_byte(&mut self, b: u8, on: impl FnMut(VtEvent)) {
        let first = !self.started;
        self.started = true;
        match b {
            b'0'..=b'9' if self.intermediate.is_none() => {
                if self.in_sub {
                    return;
                }
                if let Some(p) = self.params.get_mut(self.param) {
                    *p = (u64::from(*p) * 10 + u64::from(b - b'0')).min(u64::from(XTERM_MAX_PARAM)) as u32;
                    self.present[self.param] = true;
                }
            }
            b';' if self.intermediate.is_none() => {
                self.param += 1;
                self.in_sub = false;
            }
            b':' if self.intermediate.is_none() => (self.sub, self.in_sub) = (true, true),
            b'<'..=b'?' if first => self.prefix = Some(b),
            0x20..=0x2f if self.intermediate.is_none() => self.intermediate = Some(b),
            0x40..=0x7e => {
                self.state = State::Ground;
                self.track_cursor(b);
                self.dispatch(b, on);
            }
            // A misplaced prefix or parameter, a second intermediate, DEL or a byte above ASCII:
            // none of the sequences looked for.
            _ => self.state = State::CsiIgnore,
        }
    }

    /// DECTCEM (`CSI ? 25 h` / `l`, among other modes too), and DECSTR, which shows the cursor.
    fn track_cursor(&mut self, fin: u8) {
        match (self.prefix, self.intermediate, fin) {
            (Some(b'?'), None, b'h' | b'l') => {
                let n = (self.param + 1).min(MAX_PARAMS);
                if (0..n).any(|i| self.present[i] && self.params[i] == 25) {
                    self.signals.cursor_hidden = fin == b'l';
                }
            }
            (None, Some(b'!'), b'p') => self.signals.cursor_hidden = false,
            _ => {}
        }
    }

    fn dispatch(&self, fin: u8, mut on: impl FnMut(VtEvent)) {
        let p = |i: usize| self.present[i].then_some(self.params[i]);
        // The kitty sequences: WT's clamp, then its `gsl::narrow_cast<uint8_t>`.
        let wt = |i: usize| p(i).map(|v| v.min(MAX_PARAM));
        let byte = |v: u32| v as u8;
        // xterm.js reads the first parameter of a query, 0 when it is omitted.
        let first = p(0).unwrap_or(0);
        match (self.prefix, self.intermediate, fin) {
            // WT answers `CSI ? … u` whatever its parameters (`VTID("?u")`).
            (Some(b'?'), None, b'u') if !self.sub => on(VtEvent::Query(Query::KittyFlags)),
            (Some(b'>'), None, b'u') if !self.sub => on(VtEvent::KittyPush(byte(wt(0).unwrap_or(0)))),
            (Some(b'<'), None, b'u') if !self.sub => on(VtEvent::KittyPop(wt(0).unwrap_or(1) as usize)),
            (Some(b'='), None, b'u') if !self.sub => {
                // WT's `static_cast` to its `uint8_t` enum: only the low byte counts.
                let mode = match byte(wt(1).unwrap_or(1)) {
                    1 => Some(KittyMode::Replace),
                    2 => Some(KittyMode::Set),
                    3 => Some(KittyMode::Reset),
                    _ => None,
                };
                on(VtEvent::KittySet(byte(wt(0).unwrap_or(0)), mode));
            }
            // xterm.js's `sendDeviceAttributesPrimary`: any first parameter but 0 asks nothing.
            (None, None, b'c') if first == 0 => on(VtEvent::Query(Query::PrimaryDeviceAttributes)),
            // `requestMode`.
            (None | Some(b'?'), Some(b'$'), b'p') => on(VtEvent::Query(Query::Mode { private: self.prefix.is_some(), mode: first })),
            // `deviceStatus` (5 and 6) and `deviceStatusPrivate` (6 only).
            (None, None, b'n') if first == 5 => on(VtEvent::Query(Query::Status)),
            (None, None, b'n') if first == 6 => on(VtEvent::Query(Query::CursorPosition { private: false })),
            (Some(b'?'), None, b'n') if first == 6 => on(VtEvent::Query(Query::CursorPosition { private: true })),
            (None, Some(b'!'), b'p') => on(VtEvent::SoftReset),
            (Some(b'?'), None, b'h' | b'l') => {
                let set = fin == b'h';
                for i in 0..(self.param + 1).min(MAX_PARAMS) {
                    match p(i) {
                        Some(47 | 1047 | 1049) if !self.sub => on(VtEvent::AltScreen(set)),
                        Some(9001) => on(VtEvent::Win32Input(set)),
                        Some(m) if TRACKED_MODES.contains(&m) => on(VtEvent::PrivateMode(m as u16, set)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

/// xterm.js's mouse protocol (`CoreMouseService.activeProtocol`): one at a time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum MouseProtocol {
    #[default]
    None,
    X10,
    Vt200,
    Drag,
    Any,
}

/// xterm.js's mouse encoding (`activeEncoding`). UTF-8 (`?1005`) and urxvt (`?1015`) are not
/// supported there: they change nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum MouseEncoding {
    #[default]
    Default,
    Sgr,
    SgrPixels,
}

/// The parts of xterm.js's state that its DECRQM reports and that the engine does not keep as
/// xterm.js does: the mouse protocol and encoding (one of each at a time, `?9` and `?1016`
/// included; reset by RIS, not by DECSTR), synchronized output (`?2026`: reset by RIS and DECSTR;
/// a live xterm.js also ends one after a second it buffered a render for, which a terminal nobody
/// draws never does), and `?12`, which sets xterm.js's `cursorBlink` *option* (Kaava's terminals
/// start with it on, `main.ts` `TERMINAL_OPTIONS`; neither reset changes an option, nor does
/// DECSCUSR).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XtermModes {
    mouse: MouseProtocol,
    encoding: MouseEncoding,
    sync: bool,
    cursor_blink: bool,
}

impl Default for XtermModes {
    fn default() -> Self {
        Self { mouse: MouseProtocol::None, encoding: MouseEncoding::Default, sync: false, cursor_blink: true }
    }
}

impl XtermModes {
    /// Applies one event (xterm.js `setModePrivate` / `resetModePrivate`, `reset`, `softReset`);
    /// any other changes nothing.
    pub fn apply(&mut self, ev: VtEvent) {
        match ev {
            VtEvent::PrivateMode(m, set) => match (m, set) {
                (9, true) => self.mouse = MouseProtocol::X10,
                (1000, true) => self.mouse = MouseProtocol::Vt200,
                (1002, true) => self.mouse = MouseProtocol::Drag,
                (1003, true) => self.mouse = MouseProtocol::Any,
                (9 | 1000 | 1002 | 1003, false) => self.mouse = MouseProtocol::None,
                (1006, true) => self.encoding = MouseEncoding::Sgr,
                (1016, true) => self.encoding = MouseEncoding::SgrPixels,
                (1006 | 1016, false) => self.encoding = MouseEncoding::Default,
                (2026, on) => self.sync = on,
                (12, on) => self.cursor_blink = on,
                _ => {}
            },
            VtEvent::HardReset => *self = Self { cursor_blink: self.cursor_blink, ..Self::default() },
            VtEvent::SoftReset => self.sync = false,
            _ => {}
        }
    }
}

/// What a reply is read from: the session's engine at the query's point in the stream, and the
/// modes kept beside it.
#[derive(Clone, Copy)]
pub struct Screen<'a> {
    pub engine: &'a Engine,
    pub modes: &'a XtermModes,
}

/// DECRPM's values (xterm.js `requestMode`).
const NOT_RECOGNIZED: u8 = 0;
const PERMANENTLY_SET: u8 = 3;
const PERMANENTLY_RESET: u8 = 4;

/// xterm.js's DECRQM value for a mode (`requestMode`), from `screen`.
fn mode_value(private: bool, mode: u32, screen: Screen) -> u8 {
    let term = screen.engine.term();
    let on = |m: TermMode| term.mode().contains(m);
    let b2v = |v: bool| if v { 1 } else { 2 };
    let x = screen.modes;
    if !private {
        return match mode {
            2 => PERMANENTLY_RESET,
            4 => b2v(on(TermMode::INSERT)),
            12 => PERMANENTLY_SET,
            20 => b2v(on(TermMode::LINE_FEED_NEW_LINE)),
            _ => NOT_RECOGNIZED,
        };
    }
    match mode {
        1 => b2v(on(TermMode::APP_CURSOR)),
        // DECCOLM: only with the `setWinLines` window option, which Kaava leaves off.
        3 => NOT_RECOGNIZED,
        6 => b2v(on(TermMode::ORIGIN)),
        7 => b2v(on(TermMode::LINE_WRAP)),
        8 => PERMANENTLY_SET,
        9 => b2v(x.mouse == MouseProtocol::X10),
        12 => b2v(x.cursor_blink),
        25 => b2v(on(TermMode::SHOW_CURSOR)),
        45 => b2v(term.reverse_wraparound()),
        66 => b2v(on(TermMode::APP_KEYPAD)),
        67 | 1005 | 1015 => PERMANENTLY_RESET,
        1000 => b2v(x.mouse == MouseProtocol::Vt200),
        1002 => b2v(x.mouse == MouseProtocol::Drag),
        1003 => b2v(x.mouse == MouseProtocol::Any),
        1004 => b2v(on(TermMode::FOCUS_IN_OUT)),
        1006 => b2v(x.encoding == MouseEncoding::Sgr),
        1016 => b2v(x.encoding == MouseEncoding::SgrPixels),
        // "xterm always returns SET here".
        1048 => 1,
        47 | 1047 | 1049 => b2v(on(TermMode::ALT_SCREEN)),
        2004 => b2v(on(TermMode::BRACKETED_PASTE)),
        2026 => b2v(x.sync),
        _ => NOT_RECOGNIZED,
    }
}

/// The reply xterm.js 6.0.0 gives to `q` (`fixtures/xterm-replies.json`), `kitty` the flags in
/// effect when it was asked and `screen` the terminal's state at that point; empty if there is
/// none to give. DA1 is xterm.js's own reply (`CSI ? 1 ; 2 c`: VT100 with Advanced Video Option):
/// with no attribute 28, so OpenConsole never uses rectangular area operations (DECCRA), which
/// xterm.js lacks. Without a `screen` (the session's engine failed), CPR goes unanswered and
/// DECRQM is answered "not recognized", as before the engine existed.
pub fn reply(q: Query, kitty: u8, screen: Option<Screen>) -> Vec<u8> {
    match q {
        Query::PrimaryDeviceAttributes => b"\x1b[?1;2c".to_vec(),
        Query::KittyFlags => format!("\x1b[?{kitty}u").into_bytes(),
        Query::Status => b"\x1b[0n".to_vec(),
        Query::CursorPosition { private } => match screen {
            Some(s) => {
                let (row, col) = s.engine.cursor_report();
                format!("\x1b[{}{row};{col}R", if private { "?" } else { "" }).into_bytes()
            }
            None => Vec::new(),
        },
        Query::Mode { private, mode } => {
            let value = screen.map_or(NOT_RECOGNIZED, |s| mode_value(private, mode, s));
            format!("\x1b[{}{mode};{value}$y", if private { "?" } else { "" }).into_bytes()
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn events(chunks: &[&[u8]]) -> Vec<(usize, usize, VtEvent)> {
        let mut s = Scanner::default();
        let mut got = Vec::new();
        for (i, c) in chunks.iter().enumerate() {
            s.scan(c, |at, ev| got.push((i, at, ev)));
        }
        got
    }

    fn evs(bytes: &[u8]) -> Vec<VtEvent> {
        events(&[bytes]).into_iter().map(|(_, _, e)| e).collect()
    }

    #[test]
    fn finds_kitty_sequences_with_their_parameters_and_defaults() {
        assert_eq!(
            evs(b"\x1b[>5u\x1b[>u\x1b[<u\x1b[<3u\x1b[=7u\x1b[=7;1u\x1b[=7;2u\x1b[=7;3u\x1b[=u\x1b[?u"),
            vec![
                VtEvent::KittyPush(5),
                VtEvent::KittyPush(0),
                VtEvent::KittyPop(1),
                VtEvent::KittyPop(3),
                VtEvent::KittySet(7, Some(KittyMode::Replace)),
                VtEvent::KittySet(7, Some(KittyMode::Replace)),
                VtEvent::KittySet(7, Some(KittyMode::Set)),
                VtEvent::KittySet(7, Some(KittyMode::Reset)),
                VtEvent::KittySet(0, Some(KittyMode::Replace)),
                VtEvent::Query(Query::KittyFlags),
            ]
        );
    }

    #[test]
    fn an_explicit_zero_is_a_value_not_the_default() {
        // WT's VTParameter: `value_or(1)` only for an omitted parameter.
        assert_eq!(evs(b"\x1b[<0u"), vec![VtEvent::KittyPop(0)]);
    }

    #[test]
    fn parameters_are_clamped_then_truncated_like_wt() {
        // 300 → narrow_cast<uint8_t> = 44; 99999 clamps to 32767 → 0xFF.
        assert_eq!(evs(b"\x1b[>300u\x1b[>99999u"), vec![VtEvent::KittyPush(44), VtEvent::KittyPush(255)]);
    }

    #[test]
    fn finds_queries() {
        assert_eq!(
            evs(b"\x1b[c\x1b[0c\x1b[?2026$p\x1b[4$p\x1b[?u"),
            vec![
                VtEvent::Query(Query::PrimaryDeviceAttributes),
                VtEvent::Query(Query::PrimaryDeviceAttributes),
                VtEvent::Query(Query::Mode { private: true, mode: 2026 }),
                VtEvent::Query(Query::Mode { private: false, mode: 4 }),
                VtEvent::Query(Query::KittyFlags),
            ]
        );
    }

    #[test]
    fn other_device_attribute_requests_and_replies_are_not_da1() {
        // DA2, DA3, a DA1 reply (`CSI ? … c`), DA1 with a non-zero parameter, XTVERSION.
        assert_eq!(evs(b"\x1b[>c\x1b[=c\x1b[?1;2c\x1b[1c\x1b[>0q"), vec![]);
    }

    /// WT dispatches every `CSI ? … u` as the query, whatever its parameters
    /// (OutputStateMachineEngine.cpp `KKP_KittyKeyboardQuery = VTID("?u")`), so an app that sends
    /// `CSI ? 1 u` gets an answer there; it gets one here too.
    #[test]
    fn every_csi_question_u_is_the_kitty_query_as_in_wt() {
        let q = VtEvent::Query(Query::KittyFlags);
        assert_eq!(evs(b"\x1b[?u\x1b[?1u\x1b[?0u\x1b[?5;7u\x1b[?;u"), vec![q, q, q, q, q]);
        // Still not with an intermediate (`CSI ? 1 $ u`).
        assert_eq!(evs(b"\x1b[?1$u"), vec![]);
    }

    #[test]
    fn finds_alternate_screen_switches_and_hard_reset() {
        assert_eq!(
            evs(b"\x1b[?1049h\x1b[?1049l\x1b[?1047h\x1b[?47l\x1b[?25;1049h\x1bc\x1b[1049h"),
            vec![
                VtEvent::AltScreen(true),
                VtEvent::AltScreen(false),
                VtEvent::AltScreen(true),
                VtEvent::AltScreen(false),
                VtEvent::AltScreen(true),
                VtEvent::HardReset,
            ]
        );
    }

    #[test]
    fn reports_the_offset_just_past_each_sequence() {
        let got = events(&[b"ab\x1b[>1ucd\x1b[?u"]);
        assert_eq!(got, vec![(0, 7, VtEvent::KittyPush(1)), (0, 13, VtEvent::Query(Query::KittyFlags))]);
    }

    #[test]
    fn a_sequence_split_across_chunks_is_reported_once_where_it_completes() {
        let got = events(&[b"x\x1b", b"[", b">2", b"u", b"\x1b[?", b"u"]);
        assert_eq!(got, vec![(3, 1, VtEvent::KittyPush(2)), (5, 1, VtEvent::Query(Query::KittyFlags))]);
        // Split between ESC and `c`.
        assert_eq!(events(&[b"\x1b", b"c"]), vec![(1, 1, VtEvent::HardReset)]);
    }

    #[test]
    fn the_text_of_strings_is_not_read() {
        // OSC (BEL- and ST-terminated), DCS, SOS, PM, APC: their text, `c` and `[?u` included, is
        // no sequence; and a string's `c` right after ESC P is not RIS.
        let got = evs(b"\x1b]0;[?u c\x07\x1b]2;[>1u\x1b\\\x1bPc[?u\x1b\\\x1bXc\x1b\\\x1b^c\x1b\\\x1b_c[?1049h\x1b\\\x1b[?u");
        assert_eq!(got, vec![VtEvent::Query(Query::KittyFlags)]);
    }

    #[test]
    fn an_escape_inside_a_string_ends_it_as_in_xterm_js() {
        // xterm.js's parser leaves OSC/DCS on ESC: `ESC [` right after is a CSI sequence.
        assert_eq!(evs(b"\x1b]0;title\x1b[?u"), vec![VtEvent::Query(Query::KittyFlags)]);
        assert_eq!(evs(b"\x1b]0;title\x1b\x1b[?u"), vec![VtEvent::Query(Query::KittyFlags)]);
        assert_eq!(evs(b"\x1bP1$r\x1bc"), vec![VtEvent::HardReset]);
        // Split: the ESC that ends the string at the end of one chunk, its `[` in the next.
        assert_eq!(events(&[b"\x1b]0;t\x1b", b"[?u"]), vec![(1, 3, VtEvent::Query(Query::KittyFlags))]);
    }

    #[test]
    fn escape_intermediates_take_the_next_byte() {
        // `ESC ( c` is a charset designation, not RIS; `ESC # 8` neither.
        assert_eq!(evs(b"\x1b(c\x1b#8\x1b(B\x1bc"), vec![VtEvent::HardReset]);
    }

    #[test]
    fn controls_inside_a_csi_are_executed_and_can_or_sub_abort_it() {
        // A C0 control inside a CSI does not end it (VT500 parser); CAN aborts it, and ESC starts over.
        assert_eq!(evs(b"\x1b[>\r1u"), vec![VtEvent::KittyPush(1)]);
        assert_eq!(evs(b"\x1b[>1\x18u"), vec![]);
        assert_eq!(evs(b"\x1b[>1\x1b[?u"), vec![VtEvent::Query(Query::KittyFlags)]);
    }

    #[test]
    fn intermediates_or_a_misplaced_prefix_make_a_different_sequence() {
        // `CSI > 1 $ u`, `CSI 1 > u`, `CSI ? 1 $ y`: not kitty, not queries.
        assert_eq!(evs(b"\x1b[>1$u\x1b[1>u\x1b[?1$y\x1b[ u"), vec![]);
    }

    #[test]
    fn an_overlong_sequence_is_skipped_up_to_its_final_byte() {
        let mut long = b"\x1b[>".to_vec();
        long.extend(std::iter::repeat_n(b'1', 10_000));
        long.extend_from_slice(b"u\x1b[?u");
        // Clamped like any big number (WT clamps, it does not drop): a push of 0xFF.
        assert_eq!(evs(&long), vec![VtEvent::KittyPush(255), VtEvent::Query(Query::KittyFlags)]);
        let mut many = b"\x1b[?".to_vec();
        for _ in 0..1000 {
            many.extend_from_slice(b"1;");
        }
        many.extend_from_slice(b"1049h|\x1b[?u");
        // Parameters past the limit are ignored: 1049 is never seen.
        assert_eq!(evs(&many), vec![VtEvent::Query(Query::KittyFlags)]);
    }

    #[test]
    fn plain_text_and_utf8_produce_nothing() {
        assert_eq!(evs("héllo ─ ✳ \u{9b}?u wörld".as_bytes()), vec![]);
    }

    fn evs_c1(chunks: &[&[u8]]) -> Vec<VtEvent> {
        let mut s = Scanner::with_c1();
        let mut got = Vec::new();
        for c in chunks {
            s.scan(c, |_, ev| got.push(ev));
        }
        got
    }

    #[test]
    fn with_c1_the_8_bit_forms_are_read_as_xterm_js_reads_them() {
        let da1 = VtEvent::Query(Query::PrimaryDeviceAttributes);
        let kitty = VtEvent::Query(Query::KittyFlags);
        // CSI, also split between chunks, in the middle of its lead byte.
        assert_eq!(evs_c1(&["a\u{9b}?u b\u{9b}c".as_bytes()]), vec![kitty, da1]);
        assert_eq!(evs_c1(&[b"x\xc2", b"\x9bc"]), vec![da1]);
        // ST ends an OSC (the text after it is text again: here a C1 CSI); OSC and DCS start
        // strings; CSI starts a sequence anywhere, in a string too.
        assert_eq!(evs_c1(&["\x1b]2;t\u{9c}\u{9b}c".as_bytes()]), vec![da1]);
        assert_eq!(evs_c1(&["\u{9d}2;?u\x07\u{90}?u\u{9c}".as_bytes()]), vec![]);
        assert_eq!(evs_c1(&["\x1b]2;x\u{9b}c".as_bytes()]), vec![da1]);
        // Another C1 control ends a CSI sequence; the rest of U+0080–U+00BF is text.
        assert_eq!(evs_c1(&["\x1b[?\u{85}u ©°\u{a0}é\x1b[c".as_bytes()]), vec![da1]);
        let mut s = Scanner::with_c1();
        s.scan(b"\xc2", |_, _| {});
        assert!(!s.is_idle(), "a lead byte may start a C1 control");
        s.scan(b"\xa9", |_, _| {});
        assert!(s.is_idle());
    }

    #[test]
    fn is_idle_only_between_sequences() {
        let mut s = Scanner::default();
        assert!(s.is_idle());
        s.scan(b"\x1b[>", |_, _| {});
        assert!(!s.is_idle());
        s.scan(b"1u", |_, _| {});
        assert!(s.is_idle());
        s.scan(b"\x1b]0;t", |_, _| {});
        assert!(!s.is_idle());
    }

    fn apply_all(k: &mut KittyFlags, evs: &[VtEvent]) -> Vec<(u8, bool)> {
        evs.iter().map(|&e| {
            let changed = k.apply(e);
            (k.current(), changed)
        }).collect()
    }

    /// microsoft/terminal ut_adapter/kittyKeyboardProtocol.cpp `ScreenBufferStack`, step by step.
    #[test]
    fn main_and_alternate_screens_have_stacks_of_their_own() {
        const D: u8 = 1;
        const E: u8 = 2;
        const A: u8 = 4;
        const K: u8 = 8;
        let mut k = KittyFlags::default();
        use VtEvent::*;
        assert_eq!(k.current(), 0);
        let got = apply_all(&mut k, &[KittyPush(D), AltScreen(true), AltScreen(false), KittyPush(E), AltScreen(true), KittyPush(K)]);
        assert_eq!(got, vec![(1, true), (0, true), (1, true), (2, true), (0, true), (8, true)]);
        let got = apply_all(&mut k, &[KittyPop(1), KittyPush(A), AltScreen(false), KittyPop(1), KittyPop(1), AltScreen(true)]);
        assert_eq!(got, vec![(0, true), (4, true), (2, true), (1, true), (0, true), (0, false)]);
    }

    #[test]
    fn leaving_the_alternate_screen_empties_its_stack() {
        use VtEvent::*;
        let mut k = KittyFlags::default();
        apply_all(&mut k, &[AltScreen(true), KittyPush(5)]);
        assert_eq!(k.current(), 5);
        apply_all(&mut k, &[AltScreen(false), AltScreen(true)]);
        assert_eq!(k.current(), 0, "the alternate stack survived leaving the alternate screen");
        // Entering twice keeps it; leaving while on the main screen does nothing.
        apply_all(&mut k, &[KittyPush(3), AltScreen(true)]);
        assert_eq!(k.current(), 3);
        apply_all(&mut k, &[AltScreen(false), KittyPush(9), AltScreen(false)]);
        assert_eq!(k.current(), 9);
    }

    #[test]
    fn a_push_onto_a_full_stack_drops_the_oldest_entry() {
        use VtEvent::*;
        let mut k = KittyFlags::default();
        for f in 1..=9 {
            k.apply(KittyPush(f));
        }
        assert_eq!(k.current(), 9);
        // Eight entries are kept: 2..=9. Popping seven leaves 2; one more empties the stack.
        k.apply(KittyPop(7));
        assert_eq!(k.current(), 2);
        k.apply(KittyPop(1));
        assert_eq!(k.current(), 0);
        // Popping more than there is just empties it.
        apply_all(&mut k, &[KittyPush(4), KittyPush(6), KittyPop(100)]);
        assert_eq!(k.current(), 0);
    }

    #[test]
    fn pushed_flags_are_masked_to_the_known_ones() {
        let mut k = KittyFlags::default();
        k.apply(VtEvent::KittyPush(0xFF));
        assert_eq!(k.current(), KITTY_ALL);
    }

    #[test]
    fn set_replaces_ors_or_clears_the_top_entry_creating_one_if_empty() {
        use VtEvent::*;
        let mut k = KittyFlags::default();
        let got = apply_all(
            &mut k,
            &[
                KittySet(5, Some(KittyMode::Set)),
                KittySet(2, Some(KittyMode::Set)),
                KittySet(4, Some(KittyMode::Reset)),
                KittySet(16, Some(KittyMode::Replace)),
                KittySet(0xE0, Some(KittyMode::Set)),
            ],
        );
        assert_eq!(got, vec![(5, true), (7, true), (3, true), (16, true), (16, false)]);
        // It made one entry, which a pop removes.
        k.apply(KittyPop(1));
        assert_eq!(k.current(), 0);
        // On a non-empty stack it changes only the top.
        apply_all(&mut k, &[KittyPush(1), KittyPush(8), KittySet(2, Some(KittyMode::Replace)), KittyPop(1)]);
        assert_eq!(k.current(), 1);
    }

    /// WT casts the mode to its `uint8_t` enum (`static_cast<KittyKeyboardProtocolMode>`), so 257,
    /// 258 and 259 are 1, 2 and 3; any other mode reaches `SetKittyKeyboardProtocol` and changes
    /// no flags, but an empty stack still gets its entry first (terminalInput.cpp), which a later
    /// pop then removes.
    #[test]
    fn an_unknown_set_mode_makes_the_entry_wt_makes_and_changes_no_flags() {
        assert_eq!(
            evs(b"\x1b[=5;9u\x1b[=5;0u\x1b[=5;257u\x1b[=5;258u\x1b[=5;259u\x1b[=5;99999u"),
            vec![
                VtEvent::KittySet(5, None),
                VtEvent::KittySet(5, None),
                VtEvent::KittySet(5, Some(KittyMode::Replace)),
                VtEvent::KittySet(5, Some(KittyMode::Set)),
                VtEvent::KittySet(5, Some(KittyMode::Reset)),
                // Clamped to 32767, whose low byte is 255.
                VtEvent::KittySet(5, None),
            ]
        );
        let mut k = KittyFlags::default();
        assert!(!k.apply(VtEvent::KittySet(5, None)));
        assert_eq!((k.current(), k.main.len), (0, 1), "no entry was made on the empty stack");
        // On a non-empty stack it leaves the top alone.
        k.apply(VtEvent::KittyPush(6));
        assert!(!k.apply(VtEvent::KittySet(1, None)));
        assert_eq!((k.current(), k.main.len), (6, 2));
    }

    #[test]
    fn hard_reset_empties_both_stacks_and_returns_to_the_main_screen() {
        use VtEvent::*;
        let mut k = KittyFlags::default();
        apply_all(&mut k, &[KittyPush(1), AltScreen(true), KittyPush(2)]);
        assert!(k.apply(HardReset));
        assert_eq!(k.current(), 0);
        k.apply(AltScreen(false));
        assert_eq!(k.current(), 0, "the main stack survived RIS");
    }

    #[test]
    fn queries_change_nothing() {
        let mut k = KittyFlags::default();
        k.apply(VtEvent::KittyPush(5));
        assert!(!k.apply(VtEvent::Query(Query::KittyFlags)));
        assert_eq!(k.current(), 5);
    }

    #[test]
    fn replies_are_the_ones_a_terminal_sends() {
        assert_eq!(reply(Query::PrimaryDeviceAttributes, 5, None), b"\x1b[?1;2c");
        assert_eq!(reply(Query::KittyFlags, 0, None), b"\x1b[?0u");
        assert_eq!(reply(Query::KittyFlags, 29, None), b"\x1b[?29u");
        assert_eq!(reply(Query::Mode { private: true, mode: 2026 }, 0, None), b"\x1b[?2026;0$y");
        assert_eq!(reply(Query::Mode { private: false, mode: 4 }, 0, None), b"\x1b[4;0$y");
    }

    #[test]
    fn finds_cpr_and_dsr_as_xterm_js_dispatches_them() {
        let cpr = |private| VtEvent::Query(Query::CursorPosition { private });
        let status = VtEvent::Query(Query::Status);
        // Only the first parameter counts (`params.params[0]`); `CSI ? 5 n` and `CSI n` ask nothing.
        assert_eq!(evs(b"\x1b[6n\x1b[?6n\x1b[5n\x1b[6;1n\x1b[?5n\x1b[n\x1b[0;6n\x1b[>6n\x1b[6$n"), vec![cpr(false), cpr(true), status, cpr(false)]);
    }

    /// xterm.js reads a sub-parameter (`:`) as part of the sequence: the query stays a query, with
    /// its first parameter. WT's kitty sequences with one are none of those (as before).
    #[test]
    fn a_sub_parameter_keeps_a_query_but_not_a_kitty_sequence() {
        assert_eq!(
            evs(b"\x1b[6:1n\x1b[?1:2$p\x1b[0:1c\x1b[>1:2u\x1b[?1:2u\x1b[?1049:1h"),
            vec![
                VtEvent::Query(Query::CursorPosition { private: false }),
                VtEvent::Query(Query::Mode { private: true, mode: 1 }),
                VtEvent::Query(Query::PrimaryDeviceAttributes),
            ]
        );
    }

    #[test]
    fn query_parameters_are_clamped_as_xterm_js_clamps_them_and_kitty_ones_as_wt() {
        assert_eq!(
            evs(b"\x1b[?99999$p\x1b[?99999999999$p\x1b[>99999u\x1b[?$p\x1b[;?1$p"),
            vec![
                VtEvent::Query(Query::Mode { private: true, mode: 99_999 }),
                VtEvent::Query(Query::Mode { private: true, mode: 0x7fff_ffff }),
                VtEvent::KittyPush(255),
                VtEvent::Query(Query::Mode { private: true, mode: 0 }),
            ]
        );
    }

    #[test]
    fn reports_the_modes_kept_beside_the_engine_and_win32_input_mode() {
        assert_eq!(
            evs(b"\x1b[?1003;25;2026h\x1b[?9001l\x1b[!p\x1b[?1h\x1b[?12l"),
            vec![
                VtEvent::PrivateMode(1003, true),
                VtEvent::PrivateMode(2026, true),
                VtEvent::Win32Input(false),
                VtEvent::SoftReset,
                VtEvent::PrivateMode(12, false),
            ]
        );
    }

    /// The signals after scanning `chunks` in order, with a C1-reading scanner (the session's).
    fn signals(chunks: &[&[u8]]) -> OutputSignals {
        let mut s = Scanner::with_c1();
        for c in chunks {
            s.scan(c, |_, _| {});
        }
        s.signals().clone()
    }

    fn title(bytes: &[u8]) -> Option<String> {
        signals(&[bytes]).title
    }

    fn remote_link(chunks: &[&[u8]]) -> Option<String> {
        let mut s = Scanner::default();
        for c in chunks {
            s.scan(c, |_, _| {});
        }
        s.take_remote_link()
    }

    #[test]
    fn only_an_osc_8_link_of_remote_controls_shape_is_kept_and_taken_once() {
        const RC: &str = "https://claude.ai/code/session_01AbC";
        let drawn = format!("\x1b]8;id=rc;{RC}\x1b\\Open in Claude\x1b]8;;\x1b\\");
        assert_eq!(remote_link(&[drawn.as_bytes()]).as_deref(), Some(RC), "ST, and the closing link with no URI keeps it");
        assert_eq!(remote_link(&[format!("\x1b]8;;{RC}\x07x").as_bytes()]).as_deref(), Some(RC), "BEL");
        let (a, b) = drawn.as_bytes().split_at(12);
        assert_eq!(remote_link(&[a, b]).as_deref(), Some(RC), "split across chunks");
        // A later link of another shape doesn't hide it; near misses are none.
        assert_eq!(remote_link(&[format!("\x1b]8;;{RC}\x07\x1b]8;;https://example.com/f\x07").as_bytes()]).as_deref(), Some(RC));
        for miss in ["https://claude.ai.example.com/code/s", "http://claude.ai/code/s", "https://claude.ai/chat/s", "file:///C:/x"] {
            assert_eq!(remote_link(&[format!("\x1b]8;;{miss}\x07").as_bytes()]), None, "{miss}");
        }
        assert_eq!(remote_link(&[format!("\x1b]0;{RC}\x07").as_bytes()]), None, "a title is no link");
        // Cut at OSC_MAX: not a link (the end would be lost).
        let long = format!("\x1b]8;;https://claude.ai/code/{}\x07", "a".repeat(OSC_MAX));
        assert_eq!(remote_link(&[long.as_bytes()]), None);
        let mut s = Scanner::default();
        s.scan(drawn.as_bytes(), |_, _| {});
        assert!(s.take_remote_link().is_some());
        assert_eq!(s.take_remote_link(), None, "taken once");
        assert_eq!(s.signals(), &OutputSignals::default(), "no signal changes: no bell, no title");
    }

    #[test]
    fn the_prompt_hooks_marks_are_told_where_they_are() {
        let mut s = Scanner::with_c1();
        let mut at = |b: &[u8]| {
            s.scan(b, |_, _| {});
            s.take_shell_marks()
        };
        use ShellMark as M;
        assert_eq!(at(b"\x1b]633;E;echo a\\x3b b \\\\x\x07\x1b]133;C\x07"), [(25, M::Line("echo a; b \\x".into())), (33, M::Run)]);
        assert_eq!(at(b"out\x1b]133;D;-1\x1b\\"), [(14, M::Done(Some(-1)))]);
        assert_eq!(at(b"\x1b]133;D\x07\x1b]133;A;k=v\x07\x1b]9;9;\"C:\\a b\"\x07"), [(8, M::Done(None)), (20, M::Prompt), (35, M::Folder("C:\\a b".into()))]);
        assert_eq!(at(b"\x1b]133;"), []);
        assert_eq!(at(b"C\x07"), [(2, M::Run)], "split across reads");
        assert_eq!(at(b"\x1b]133;Z\x07\x1b]633;P;x\x07\x1b]9;4;1;5\x07\x1b]9;hi\x07"), [], "nothing of ours");
        let long = [b"\x1b]633;E;".as_slice(), &[b'a'; OSC_MAX], b"\x07"].concat();
        assert_eq!(at(&long), [], "a line cut short is not the line");
    }

    #[test]
    fn osc_0_and_2_set_the_title_ended_by_bel_or_st_in_7_and_8_bit_forms() {
        assert_eq!(title(b"\x1b]0;one\x07"), Some("one".into()));
        assert_eq!(title(b"\x1b]2;two\x1b\\"), Some("two".into()));
        assert_eq!(title("\u{9d}0;c1 osc\u{9c}".as_bytes()), Some("c1 osc".into()));
        assert_eq!(title("\u{9d}2;c1 osc, bel\x07".as_bytes()), Some("c1 osc, bel".into()));
        assert_eq!(title("\x1b]0;◐ Basic arithmetic question\x07".as_bytes()), Some("◐ Basic arithmetic question".into()));
        // ESC ends the string (xterm.js: OSC_END, then ESCAPE), whatever follows it.
        assert_eq!(title(b"\x1b]0;cut\x1b[0m"), Some("cut".into()));
        // `OSC 0 ;` (Claude Code at exit) and a bare `OSC 2`: an empty title, not none.
        assert_eq!(title(b"\x1b]0;\x07"), Some(String::new()));
        assert_eq!(title(b"\x1b]2\x07"), Some(String::new()));
        assert_eq!(title(b"\x1b]0;a\x07\x1b]2;b\x07"), Some("b".into()), "the last one counts");
    }

    #[test]
    fn other_strings_set_no_title() {
        assert_eq!(title(b"\x1b]1;icon name\x07"), None, "OSC 1 is the icon name");
        assert_eq!(title(b"\x1b]8;;https://example.com\x07link\x1b]8;;\x07"), None);
        assert_eq!(title(b"\x1bP0;title\x1b\\\x1b_0;title\x1b\\\x1b^0;x\x07\x1bX0;x\x07"), None, "DCS, APC, PM, SOS");
        assert_eq!(title(b"\x1b]0;aborted\x18"), None, "CAN aborts the string");
        assert_eq!(title(b"\x1b]0;aborted\x1a"), None, "SUB aborts the string");
        assert_eq!(title(b"\x1b]10;?\x07"), None);
        assert_eq!(title(b"text \x1b[0m 0;not osc\x07"), None);
    }

    #[test]
    fn a_title_split_across_chunks_at_every_byte_is_the_same() {
        let whole = "x\x1b]0;◐ Ping 127.0.0.1\x07y\u{9d}2;✳ done\u{9c}\x07".as_bytes();
        let want = signals(&[whole]);
        assert_eq!(want, OutputSignals { title: Some("✳ done".into()), bells: 1, ..OutputSignals::default() });
        for cut in 0..=whole.len() {
            assert_eq!(signals(&[&whole[..cut], &whole[cut..]]), want, "cut at {cut}");
        }
        // And one byte at a time.
        let bytes: Vec<&[u8]> = whole.chunks(1).collect();
        assert_eq!(signals(&bytes), want);
    }

    #[test]
    fn a_bel_in_text_or_a_sequence_rings_one_inside_or_ending_a_string_does_not() {
        assert_eq!(signals(&[b"done\x07"]).bells, 1);
        assert_eq!(signals(&[b"\x07\x07\x07"]).bells, 3);
        assert_eq!(signals(&[b"\x1b[3\x07m"]).bells, 1, "a C0 control inside a CSI is executed");
        assert_eq!(signals(&[b"\x1b\x07"]).bells, 1, "and after ESC");
        assert_eq!(signals(&[b"\x1b]0;t\x07"]).bells, 0, "ends an OSC");
        assert_eq!(signals(&[b"\x1b]0;t\x1b\x07"]).bells, 1, "after the ESC that ended the OSC");
        assert_eq!(signals(&[b"\x1bPq\x07"]).bells, 0, "ends a DCS");
        assert_eq!(signals(&["\u{9d}0;t\x07".as_bytes()]).bells, 0, "ends a C1 OSC");
        assert_eq!(signals(&[b"\x1b]0;t", b"\x07"]).bells, 0, "split from its OSC");
    }

    #[test]
    fn the_cursor_follows_dectcem_and_both_resets() {
        assert!(!signals(&[b""]).cursor_hidden);
        assert!(signals(&[b"\x1b[?25l"]).cursor_hidden);
        assert!(!signals(&[b"\x1b[?25l\x1b[?25h"]).cursor_hidden);
        assert!(signals(&[b"\x1b[?1049;25l"]).cursor_hidden, "among other modes");
        assert!(!signals(&[b"\x1b[25l"]).cursor_hidden, "ANSI mode 25 is not DECTCEM");
        assert!(!signals(&[b"\x1b[?25l\x1bc"]).cursor_hidden, "RIS shows it");
        assert!(!signals(&[b"\x1b[?25l\x1b[!p"]).cursor_hidden, "DECSTR shows it");
        assert!(signals(&[b"\x1b[?25l", b"\x1b[?2", b"5"]).cursor_hidden, "a half-read sequence changes nothing yet");
        assert!(!signals(&[b"\x1b[?25l", b"\x1b[?2", b"5h"]).cursor_hidden);
        assert!(signals(&["\u{9b}?25l".as_bytes()]).cursor_hidden, "C1 CSI");
        assert!(!signals(&[b"\x1b]0;[?25l\x07"]).cursor_hidden, "inside a title it is text");
        let s = signals(&[b"\x1b]0;x\x1b[?25l\x07"]);
        assert!(s.cursor_hidden && s.title.as_deref() == Some("x"), "an ESC ends the title, and what follows is a sequence: {s:?}");
    }

    #[test]
    fn progress_and_notifications() {
        assert_eq!(signals(&[b"\x1b]9;4;1;50\x07"]).progress, Some((1, 50)));
        assert_eq!(signals(&[b"\x1b]9;4;3\x1b\\"]).progress, Some((3, 0)), "indeterminate, no value");
        assert_eq!(signals(&[b"\x1b]9;4;1;250\x07"]).progress, Some((1, 100)), "the value is clamped");
        assert_eq!(signals(&[b"\x1b]9;4;1;50\x07\x1b]9;4;0\x07"]).progress, Some((0, 0)), "cleared");
        assert_eq!(signals(&[b"\x1b]9;4;7;50\x07"]).progress, None, "no such state");
    }

    /// The program status protocol, revision 0.4: a record per id, the one that waits for its user first.
    #[test]
    fn a_programs_parts_are_told_apart_and_its_question_comes_first() {
        let say = |all: &[&str]| {
            let text: String = all.iter().map(|t| format!("\x1b]7501;{t}\x1b\\")).collect();
            signals(&[text.as_bytes()]).agent.map(|a| (a.app, a.state, a.kind))
        };
        let is = |app: &str, state: &str, kind: Option<&str>| Some((app.to_owned(), state.to_owned(), kind.map(str::to_owned)));
        let root = "state=working:app=grok";
        assert_eq!(say(&[root, "state=done:id=s1/helper"]), is("grok", "working", None), "a part that is done is not the program");
        assert_eq!(say(&[root, "state=blocked:id=s1/helper:kind=permission"]), is("grok", "blocked", Some("permission")), "its app is the program's");
        assert_eq!(say(&[root, "state=blocked:id=s1/helper", "state=working:id=s1/helper"]), is("grok", "working", None), "answered");
        assert_eq!(say(&[root, "state=blocked:id=s1/helper", "state=clear:id=s1"]), is("grok", "working", None), "cleared with what it stood beneath");
        assert_eq!(say(&[root, "state=blocked:id=s10", "state=clear:id=s1"]), is("grok", "blocked", None), "another's id");
        assert_eq!(say(&[root, "state=blocked:id=s1", "state=clear"]), None, "all of it");
        // What it says beside its state: a long message, first or last, and pairs not known.
        let msg = "QUJD".repeat(600);
        assert_eq!(say(&[&format!("msg={msg}:title=QUJD:state=blocked:app=grok:kind=question:new=1")]), is("grok", "blocked", Some("question")));
        assert_eq!(say(&["state=working:app=grok:kind=question"]), is("grok", "working", None), "a kind is a block's only");
        // Not the protocol's: nothing changes.
        for bad in ["state=thinking:app=grok", "state=idle:app=grok:id=a//b", "state=idle:app=grok:id=a b", "app=grok", "?x", ""] {
            assert_eq!(say(&[root, bad]), is("grok", "working", None), "{bad:?}");
        }
        let many: Vec<String> = (0..200).map(|i| format!("state=working:app=grok:id=p{i}")).collect();
        let mut s = Scanner::default();
        many.iter().for_each(|m| s.scan(format!("\x1b]7501;{m}\x07").as_bytes(), |_, _| {}));
        assert_eq!(s.records.0.len(), RECORDS_MAX);
        assert_eq!(signals(&[b"\x1b]7501;state=working:app=grok\x07\x1bc"]).agent, None, "a full reset");
    }

    #[test]
    fn whether_the_protocol_is_read_is_asked_with_a_lone_question_mark() {
        let asked = |b: &[u8]| {
            let mut s = Scanner::default();
            s.scan(b, |_, _| {});
            (s.take_status_asked(), s.take_status_asked())
        };
        assert_eq!(asked(b"\x1b]7501;?\x1b\\\x1b[c"), (true, false), "once");
        assert_eq!(asked(b"\x1b]7501;?\x07"), (true, false));
        assert_eq!(asked(b"\x1b]7501;state=idle:app=grok\x07"), (false, false));
        assert_eq!(asked(STATUS_REPLY), (false, false), "echoed back, the reply asks nothing");
    }

    /// Codex CLI 0.179's own reports, as recorded (H-P1, 2026-12-20).
    #[test]
    fn an_agents_own_state_report_is_kept_until_it_clears() {
        let r = |state: &str, kind: Option<&str>| Some(kaava_ipc::AgentReport { app: "codex".into(), state: state.into(), kind: kind.map(String::from) });
        assert_eq!(signals(&[b"\x1b]7501;state=working:app=codex\x07"]).agent, r("working", None));
        assert_eq!(signals(&[b"\x1b]7501;state=blocked:app=codex:kind=permission\x1b\\"]).agent, r("blocked", Some("permission")));
        assert_eq!(signals(&[b"\x1b]7501;state=blocked:app=codex:kind=permission:id=startup/trust\x07"]).agent, r("blocked", Some("permission")), "an id is no part of it");
        assert_eq!(signals(&[b"\x1b]7501;state=idle:app=codex\x07\x1b]7501;state=clear\x07"]).agent, None, "cleared when it left");
        assert_eq!(signals(&[b"\x1b]7501;state=blocked:app=codex:id=startup/trust\x07\x1b]7501;state=clear:id=startup/trust\x07"]).agent, None, "a block cleared");
        assert_eq!(signals(&[b"\x1b]7501;state=done:app=codex\x07\x1b]7501;state=working\x07"]).agent, r("done", None), "no app: ignored");
        assert_eq!(signals(&[b"\x1b]7501;state=done:app=codex\x07\x1b]7501;garbage\x07"]).agent, r("done", None), "no key: ignored");
        assert_eq!(signals(&[b"\x1b]7501;state=done:app=codex\x07\x1b]7501;state=idle:app=\xc3\xa9\x07"]).agent, r("done", None), "not ASCII: ignored");
        assert_eq!(signals(&[b"\x1b]7501;state=working:app=codex", b"\x07"]).agent, r("working", None), "split across reads");
        assert_eq!(signals(&[b"\x1b]7501;state=working:app=codex\x07"]).bells, 0, "no notification");
        // Notifications ring as a bell does: OSC 9 text (iTerm2), OSC 777 notify, OSC 99 (kitty).
        assert_eq!(signals(&[b"\x1b]9;Claude is waiting\x07"]).bells, 1);
        assert_eq!(signals(&[b"\x1b]777;notify;Claude;done\x07"]).bells, 1);
        assert_eq!(signals(&[b"\x1b]99;i=1:d=0;Hello\x1b\\"]).bells, 1);
        // ConEmu's numbered OSC 9 commands are not notifications: 9;9 is the working directory
        // many Windows prompts send at every prompt.
        assert_eq!(signals(&[b"\x1b]9;9;C:\\work\x07\x1b]9;1;100\x07\x1b]9;12\x07"]).bells, 0);
        assert_eq!(signals(&[b"\x1b]777;other;x\x07"]).bells, 0);
        assert_eq!(signals(&[b"\x1b]9;4;1;50\x07"]).bells, 0, "progress is no notification");
    }

    #[test]
    fn a_long_string_is_never_buffered_past_its_cap() {
        let mut s = Scanner::with_c1();
        let mut clip = b"\x1b]52;c;".to_vec();
        clip.extend(std::iter::repeat_n(b'A', 100_000));
        s.scan(&clip, |_, _| {});
        assert_eq!(s.osc_buffered(), 0, "an OSC that sets nothing is not kept once its number is known");
        let mut long = b"\x1b]0;".to_vec();
        long.extend(std::iter::repeat_n(b'x', 100_000));
        s.scan(&long, |_, _| {});
        assert!(s.osc_buffered() <= OSC_MAX, "{}", s.osc_buffered());
        s.scan(b"\x07", |_, _| {});
        assert_eq!(s.signals().title.as_ref().map(String::len), Some(OSC_MAX), "the title is cut at the cap");
        // A cut that falls inside a character keeps only whole characters.
        let mut s = Scanner::with_c1();
        let mut wide = b"\x1b]0;".to_vec();
        wide.extend("é".repeat(OSC_MAX).as_bytes());
        wide.push(0x07);
        s.scan(&wide, |_, _| {});
        let t = s.signals().title.clone().unwrap();
        assert!(t.chars().all(|c| c == 'é') && !t.is_empty() && t.len() <= OSC_MAX, "{}", t.len());
    }

    #[test]
    fn signals_add_no_events() {
        // The kitty, query and mode events are what they were, signals or not.
        assert_eq!(evs(b"\x1b]0;[c\x07\x07\x1b[?25l\x1b]9;4;1;5\x07\x1b[c"), vec![VtEvent::Query(Query::PrimaryDeviceAttributes)]);
    }

    #[test]
    fn xterm_modes_follow_xterm_js() {
        let mut m = XtermModes::default();
        let apply = |m: &mut XtermModes, evs: &[VtEvent]| evs.iter().for_each(|&e| m.apply(e));
        assert!(m.cursor_blink, "Kaava's terminals start with cursorBlink on");
        apply(&mut m, &[VtEvent::PrivateMode(1003, true), VtEvent::PrivateMode(1000, false)]);
        assert_eq!(m.mouse, MouseProtocol::None, "resetting any protocol turns the mouse off");
        apply(&mut m, &[VtEvent::PrivateMode(9, true), VtEvent::PrivateMode(1006, true), VtEvent::PrivateMode(1016, true)]);
        assert_eq!((m.mouse, m.encoding), (MouseProtocol::X10, MouseEncoding::SgrPixels));
        apply(&mut m, &[VtEvent::PrivateMode(2026, true), VtEvent::PrivateMode(12, false), VtEvent::SoftReset]);
        assert_eq!((m.mouse, m.sync, m.cursor_blink), (MouseProtocol::X10, false, false), "DECSTR ends sync only");
        apply(&mut m, &[VtEvent::PrivateMode(2026, true), VtEvent::HardReset]);
        assert_eq!(m, XtermModes { cursor_blink: false, ..XtermModes::default() }, "RIS resets all but the option");
    }
}
