//! Kaava Remote (`docs/design/phone-remote/DESIGN.md`, section 10): a paired phone sees and drives
//! every tab, whatever runs in it. Off unless the user turns [`PHONE_REMOTE_SETTING`] on.
//!
//! - **Typing** ([`RemoteInput`]): text, a paste or named keys, never raw bytes: the supervisor
//!   makes the bytes for what the program's terminal is set to. [`RemoteGuard`] says what the user
//!   had seen; the check and the write are one step on the PC, so an answer meant for one question
//!   can't reach the next. Answered `remote_input_ok` or `remote_input_refused`, by its `id`.
//! - **Seeing** ([`RemoteView`]): `view_open` sends the tab's screen and its last lines, then only
//!   the rows that change, as fast as the phone says `view_ack` and at most ten times a second.
//! - **Size:** one holder at a time, the PC or one phone (`size_take`, `size_release`, `sized`).
//!   While a phone holds it, the PC's `resize` is kept as its wish. It goes back when the PC is used
//!   (it says `size_release`), [`SIZE_GRACE`] after the phone has gone, or with the setting off.
//! - **Finding a tab** ([`RemoteWorkspace`]): the desktop tells the supervisor its projects and its
//!   tabs' names (`workspace`); phones that `watch_workspace` are told them without the folders. The
//!   phone starts a tab by a project's id, never a path or a command.
//! - **The PIN**, if the user set one: a phone away for [`PIN_AFTER`] is told `remote_locked` until it
//!   says `remote_unlock`; the supervisor answers it nothing else, reads included.
//! - **Once only:** an `id` already written in the last minute is answered `ok` and not written
//!   again. Nothing is kept to send later.

use serde::{Deserialize, Serialize};

use crate::{
    SessionId,
    peek::{PeekRun, PeekStyle},
};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands this module's messages.
pub const FEATURE_PHONE_REMOTE: &str = "phone_remote";
/// The desktop's setting "Kaava Remote": `on` or `off` (absent: off). Distinct from `phone` (the
/// companion's bridge); `set_setting` is refused for the bridge's role.
pub const PHONE_REMOTE_SETTING: &str = "phone_remote";
/// The longest `id`, in bytes (`A-Z a-z 0-9 - _ .`).
pub const MAX_REMOTE_ID: usize = 64;
/// The most items in one [`RemoteInput`].
pub const MAX_REMOTE_ITEMS: usize = 64;
/// The most text in one [`RemoteInput`], in bytes, over all its items.
pub const MAX_REMOTE_TEXT: usize = 64 * 1024;

/// How long a phone that has gone (a tunnel, a locked screen) keeps a tab's size.
pub const SIZE_GRACE: std::time::Duration = std::time::Duration::from_secs(120);
/// The smallest size a phone may ask for.
pub const MIN_PHONE_SIZE: (u16, u16) = (20, 5);
/// The most history a view may ask for, in rows.
pub const MAX_VIEW_LINES: u16 = 1000;

/// `view`: a tab's screen now. Every row has a number for good: screen row `y` is row `top + y`, and
/// keeps that number once it has scrolled into the history. The phone keeps the rows it was sent
/// and replaces those in `changed`; `full`: it forgets them first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteView {
    pub session_id: SessionId,
    /// Said back in `view_ack`; no other view comes before that.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
    pub cols: u16,
    pub rows: u16,
    pub top: u64,
    /// A phone holds the tab's size.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub phone: bool,
    /// The program is on the alternate screen: it has no history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
    /// The program reads the mouse: scrolling is its own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mouse: bool,
    /// `[column, screen row]`, while it is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<[u16; 2]>,
    /// Output comes faster than anyone can read: two pictures a second.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fast: bool,
    /// The styles `changed`'s runs name by place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<PeekStyle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<RemoteRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRow {
    pub at: u64,
    pub runs: Vec<PeekRun>,
    /// The terminal wrapped it: its text goes on in the next row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrapped: bool,
}

/// A phone not heard from for this long is asked for the PIN again.
pub const PIN_AFTER: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// Wrong PINs in a row before a phone is locked out, until the PIN is removed on the PC.
pub const PIN_TRIES: u8 = 5;
/// The PIN's digits.
pub const PIN_DIGITS: usize = 6;
/// The most tabs phones may start in an hour, together.
pub const MAX_REMOTE_STARTS: usize = 20;
/// The most of an answer sent, in bytes.
pub const MAX_ANSWER: usize = 64 * 1024;

/// The desktop's projects, in its order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteWorkspace {
    pub projects: Vec<RemoteProject>,
    /// ([`FEATURE_PHONE_TASKS`]) The tasks open in the desktop's window, in its list's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<RemoteTask>,
    /// ([`crate::FEATURE_PHONE_DUO`]) This window takes `duo_asked`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub duo: bool,
    /// ([`crate::FEATURE_PHONE_DUO`]) The critiques and discussions under way, and each pair's last one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duos: Vec<crate::RemoteDuo>,
    /// The supervisor's own word, to phones: the desktop that said this is still there. Without it
    /// how far a task is may be old, and none can be given.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

/// The feature: tasks (`kaava_ipc::task`) are told in [`RemoteWorkspace::tasks`], and `task_see` and
/// `task_give` are understood. A phone never names a copy's folder, brings nothing in and removes
/// nothing: that is the desktop's alone.
pub const FEATURE_PHONE_TASKS: &str = "phone_tasks";
/// The longest diff a phone is sent, in bytes, cut at a line's end.
pub const MAX_PHONE_DIFF: usize = 96 * 1024;
/// The most tasks one tab may have open: each is a session of its own, on the user's plan.
pub const MAX_TAB_TASKS: usize = 6;

/// A task given from a tab: an agent at work in its own copy of the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTask {
    /// The desktop's own number for it.
    pub id: u64,
    /// Its agent's tab, once it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
    /// The tab it was given from, while that is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<SessionId>,
    pub title: String,
    /// `claude`, `codex`, `grok`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub stage: RemoteStage,
    /// What went wrong, for [`RemoteStage::Failed`]. To phones: a plain sentence, never a folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// What it changed that is not in the project yet, as last counted.
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    /// The other tasks that changed files this one changed too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same: Vec<RemoteSame>,
    /// To phones: a word that changes with what it changed, as last counted, whatever the counts say. It
    /// tells nothing else, and is another one after the supervisor's restart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
    /// [`crate::TaskChanges::tree`] as last counted. The supervisor's alone: a phone gets its `mark`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<String>,
    /// Its copy's folder. The supervisor's alone: no phone is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
}

/// Another task, and the files both changed (at most 20 named).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSame {
    pub title: String,
    pub files: Vec<String>,
}

/// How far a task is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteStage {
    /// Its copy is being made, or its agent starts.
    Making,
    /// Its agent is there and not seen to have begun: it may ask something of its own first.
    NotBegun,
    Working,
    NeedsYou,
    /// Its turn ended; its changes are being counted.
    Counting,
    /// It rests, and changed nothing that is not in the project.
    Nothing,
    /// Changes to look at.
    Ready,
    /// They are being brought in, at the PC.
    Bringing,
    BroughtIn,
    /// Not brought in: the project's files changed there too.
    Conflict,
    /// It never started, or its copy can't be read ([`RemoteTask::why`]).
    Failed,
    /// Its copy's folder is gone.
    Gone,
    /// A value this build doesn't know (a newer desktop's). Never sent by this build.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteProject {
    /// The desktop's own, opaque to everyone else.
    pub id: String,
    pub name: String,
    /// Where a tab started in it opens. The supervisor's alone: no phone is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The colour the user gave it, by its word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub tabs: Vec<RemoteTab>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTab {
    pub session_id: SessionId,
    pub name: String,
    /// ([`FEATURE_PHONE_TASKS`]) The agents that can be given a task from this tab now: none for a
    /// shell, a task's own tab, or one with [`MAX_TAB_TASKS`] open.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gives: Vec<String>,
    /// ([`crate::FEATURE_PHONE_DUO`]) The agent that would critique what this tab builds: its partner
    /// on the PC, or one opened beside it for that. Absent: none would.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critic: Option<String>,
}

/// What a tab's agent is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteState {
    Working,
    NeedsYou,
    /// At its prompt, a turn finished.
    Done,
    /// At its prompt, nothing finished yet that the supervisor saw.
    Idle,
}

/// What a phone may start: one word on the wire, `shell`, `claude`, or another agent's id
/// ([`crate::AgentInfo::id`]: `codex`, `grok`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum RemoteKind {
    Shell,
    Claude,
    Agent(String),
}

impl From<String> for RemoteKind {
    fn from(word: String) -> Self {
        match word.as_str() {
            "shell" => Self::Shell,
            "claude" => Self::Claude,
            _ => Self::Agent(word),
        }
    }
}

impl From<RemoteKind> for String {
    fn from(kind: RemoteKind) -> Self {
        match kind {
            RemoteKind::Shell => "shell".into(),
            RemoteKind::Claude => "claude".into(),
            RemoteKind::Agent(id) => id,
        }
    }
}

/// An agent's last finished answer, as it wrote it (Markdown).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAnswer {
    pub text: String,
    /// What it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// Longer than [`MAX_ANSWER`]: its start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// The feature: `view_scroll` is understood.
pub const FEATURE_PHONE_SCROLL: &str = "phone_scroll";
/// The most lines one `view_scroll` moves.
pub const MAX_SCROLL: u16 = 60;
/// The feature: `talk` is understood.
pub const FEATURE_PHONE_TALK: &str = "phone_talk";
/// The most items one `talk` answer holds.
pub const MAX_TALK: usize = 600;

fn is_false(b: &bool) -> bool {
    !*b
}

/// One thing in an agent's conversation, in its order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TalkItem {
    /// The user's words.
    You {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        /// It was taken up in the middle of a turn, or that is not known: what is said after it may
        /// answer an earlier one too.
        #[serde(default, skip_serializing_if = "is_false")]
        mid: bool,
    },
    /// The agent's words (Markdown).
    Said {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
    },
    /// A short note the agent wrote on its way, between two things it did.
    Noted {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
    },
    /// A tool call: `what` its command, files or subject, `about` its own words for it.
    Did {
        id: String,
        tool: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        what: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        about: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
    },
    /// Tool call `id` came back.
    Ended { id: String, state: TalkState },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkState {
    Done,
    Failed,
}

/// Part of conversation `conv`: its bytes `from..to`. The phone's own `from` back: what is new since;
/// another: start over with these. `more`: there is more before them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTalk {
    pub conv: String,
    pub from: u64,
    pub to: u64,
    pub items: Vec<TalkItem>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// The feature: `talk_step` is understood.
pub const FEATURE_PHONE_STEPS: &str = "phone_steps";
/// The most bytes of a step's output, and of all its changes together, a phone is sent.
pub const MAX_STEP_OUTPUT: usize = 8 * 1024;
pub const MAX_STEP_CHANGES: usize = 24 * 1024;

/// What one tool call printed and changed, asked for when its line is opened.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteStep {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub output: String,
    /// `output` is a part: its end for a command, its start for anything else.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<RemoteChange>,
}

/// A file's change: lines that start with `+`, `-` or a space; one with `@@` stands for what is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteChange {
    pub path: String,
    pub diff: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// The feature: `last_answer` is answered to the desktop whether or not Kaava Remote is on (its
/// "Send answer to…"); to a phone, only while it is on.
pub const FEATURE_ANSWER_DESK: &str = "answer_desk";

/// The feature: `shell_commands` is understood.
pub const FEATURE_PHONE_SHELLS: &str = "phone_shells";

/// A shell's commands, oldest first: those that changed since the phone's `after`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteShell {
    /// Which shell this is, for good (a session's number is used again): with another, start over.
    pub run: String,
    /// The phone's next `after`.
    pub rev: u64,
    /// The oldest command the PC still has; the phone forgets those before it.
    pub first: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<RemoteCommand>,
}

/// One command and what it printed, from the shell's prompt hook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteCommand {
    pub n: u64,
    /// Its line. Absent: it named no program, and may be anything (a password typed by mistake).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub at: u64,
    /// Absent: it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<u64>,
    /// Absent once ended: the shell did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    /// It took the whole screen: there is nothing to show here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub screen: bool,
    /// `rows` are only its last.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    pub cols: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<PeekStyle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<RemoteRow>,
}

/// `remote_input`: `items` typed in order into session `session_id`, all or none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteInput {
    pub session_id: SessionId,
    pub id: String,
    pub items: Vec<RemoteItem>,
    #[serde(default, skip_serializing_if = "RemoteGuard::is_empty")]
    pub guard: RemoteGuard,
    /// ([`FEATURE_PHONE_PHOTOS`]) Pictures the agent gets before `items`, by the names `photo_kept`
    /// gave: each is pasted as its file's path, which Claude and Codex attach. No `guard.rows` with them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<String>,
}

/// The feature: `photo_put` and [`RemoteInput::photos`] are understood. The pictures are kept in Kaava's
/// own folder, never in the project, for [`PHOTO_DAYS`]; a phone is told a name, never the folder.
pub const FEATURE_PHONE_PHOTOS: &str = "phone_photos";
/// The most pictures with one message.
pub const MAX_PHOTOS: usize = 10;
/// The largest picture (a JPEG; the phone makes it smaller first): with its base64 it is still one
/// message of the phone's channel (2 MiB).
pub const MAX_PHOTO_BYTES: usize = 1_400_000;
/// How long a picture is kept, and the most there are at once (the oldest go first).
pub const PHOTO_DAYS: u64 = 7;
pub const MAX_PHOTOS_KEPT: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemoteItem {
    /// Characters as typed: no control character.
    Text { text: String },
    /// A text pasted whole (tabs and newlines allowed), then Enter if `enter`. A program that takes
    /// no bracketed paste would run each line as it arrives: refused
    /// ([`RemoteRefusal::Lines`]) unless `lines`, the user's yes to that.
    Paste {
        text: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        enter: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lines: bool,
    },
    Key { name: RemoteKey },
}

/// The keys a phone has buttons for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteKey {
    Enter,
    Esc,
    Tab,
    ShiftTab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    CtrlC,
    CtrlD,
    CtrlL,
    CtrlO,
    CtrlR,
    CtrlZ,
}

/// What must still be true when the PC writes; empty: nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteGuard {
    /// These rows of the visible screen hold exactly these texts (spaces at the end aside).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<GuardRow>,
    /// The tab isn't asking anything: a sent text's Enter would pick the marked answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_asking: bool,
}

impl RemoteGuard {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && !self.not_asking
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardRow {
    /// From the top of the visible screen, 0 first.
    pub row: u16,
    pub text: String,
}

/// Why nothing was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteRefusal {
    /// Kaava Remote is off on the PC.
    Off,
    NoSession,
    /// The tab's program has ended, or takes no input yet.
    Ended,
    /// The tab is asking something.
    Asking,
    /// The screen no longer shows what the guard says.
    Changed,
    /// More than one line, and the program would run each as it arrives.
    Lines,
    /// An empty, too long or malformed message, or a control character in a text.
    Bad,
    /// No such project on the desktop now.
    NoProject,
    /// [`MAX_REMOTE_STARTS`] in the last hour.
    Limit,
    /// The PC could not start it.
    Failed,
    /// Kaava's window is not open on the PC, and only it can do this.
    NoWindow,
    /// This tab can't be given a task now: it has [`MAX_TAB_TASKS`] open, or runs no agent that could.
    NoTask,
    /// Not a JPEG of at most [`MAX_PHOTO_BYTES`], or that picture is no longer kept.
    NoPhoto,
}

/// What a phone did, for the PC's record: never what was typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteAct {
    Typed,
    Started,
    Closed,
}

/// One entry of the record ([`crate::ServerMsg::RemoteLog`]): `phone` did `act` in tab `tab`, first at
/// `at`, last at `last` (Unix ms), `count` times. `session_id`: the tab, in this run of the supervisor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteDid {
    pub id: u64,
    pub at: u64,
    pub last: u64,
    pub count: u32,
    pub act: RemoteAct,
    pub phone: String,
    pub tab: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<SessionId>,
}
