use serde::{Deserialize, Serialize};

pub type SessionId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    Claude,
    Shell,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: SessionId,
    pub title: String,
    pub program: Program,
    pub alive: bool,
    pub exit_code: Option<u32>,
    /// The folder the session runs in, as its console was started: the spawn's `cwd`, or the
    /// user's profile folder when that was null. Optional and additive: an older supervisor
    /// leaves it out (and so does this one when it is `None`), and a protocol-v1 client, whose
    /// `SessionInfo` has no such field, ignores it (no `deny_unknown_fields` here).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// The session's stable key: a UUID v4, canonical and lowercase, made at spawn. Unlike
    /// `session_id`, a counter that starts again with every supervisor run, it names the session
    /// across runs (its saved state, its tab, its agent link: [`FEATURE_PERSIST`]). Optional and
    /// additive, as `cwd`: sent to every client, ignored by a protocol-v1 one; absent from an
    /// older supervisor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// Client → supervisor, sent as WebSocket text frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { token: String },
    /// `cols` x `rows`: at most 1000 x 500 (larger is clamped to it); 0 of either is refused
    /// (`error` "bad size ..."). The supervisor's `session::session_size`.
    Spawn { program: Program, cwd: Option<String>, cols: u16, rows: u16 },
    List,
    Attach { session_id: SessionId },
    Detach { session_id: SessionId },
    Input { session_id: SessionId, data: String },
    /// The same limits as [`ClientMsg::Spawn`]'s size: clamped to 1000 x 500, 0 refused. The
    /// console and the session's terminal state get the same, clamped, size.
    Resize { session_id: SessionId, cols: u16, rows: u16 },
    /// Kills a live session; removes an already-exited session from the list.
    Kill { session_id: SessionId },
    Shutdown,
    /// Optional, and only to a supervisor whose `welcome` lists [`FEATURE_FOCUS`]: the session the
    /// client shows. Its output is sent first and it is the last to be overrun when the client
    /// falls behind; a hidden session that keeps flooding after an overrun is resynced once it is
    /// shown or has quietened down. No reply. Sent on every tab switch, and after each `welcome`.
    Focus { session_id: SessionId },
    /// Optional, and only to a supervisor whose `welcome` lists [`FEATURE_PAUSE`]: stop sending
    /// this session's live output on this connection (a hidden tab). Attaches it first if it is
    /// not attached here (without `Attached` or a replay). While it is paused the client gets no
    /// output for it, only [`ServerMsg::Activity`] once, at its first output after the pause, and
    /// `Exited` when it ends; output already on its way still arrives and must be parsed as usual
    /// (it may hold queries the client is to answer). The supervisor answers the queries in output
    /// a paused session writes. No reply.
    Pause { session_id: SessionId },
    /// Optional ([`FEATURE_PAUSE`]): stream the session again (the tab is shown). A paused session
    /// is caught up atomically, as by an attach: an `Attached` and the frame after it, then live
    /// output. The client applies them exactly as `Attached` says (`catch_up` or not); what the
    /// frame holds is the supervisor's choice (today: with `catch_up`, the output written since the
    /// client last received any, when the scrollback still holds all of it; without, the whole
    /// scrollback). Attaches a session that is not attached here; does nothing for one that
    /// streams. No reply but those.
    Resume { session_id: SessionId },
    /// Optional ([`FEATURE_SIGNALS`]): send this connection [`ServerMsg::Signals`] for every
    /// session from now on, starting with one for each session that has any signals already. No
    /// reply but those. A client that never sends it gets none.
    WatchSignals,
}

/// In [`ServerMsg::Welcome`]'s `features`: the supervisor understands [`ClientMsg::Focus`].
pub const FEATURE_FOCUS: &str = "focus";
/// In [`ServerMsg::Welcome`]'s `features`: the supervisor tracks each session's kitty keyboard
/// flags, and sends them (`Attached::kitty_flags`, [`ServerMsg::Kitty`]). Only then may a client
/// answer an app's kitty query (`CSI ? u`) or send kitty-encoded keys: an older supervisor runs
/// sessions under a console host that swallows the protocol.
pub const FEATURE_KITTY: &str = "kitty";
/// In [`ServerMsg::Welcome`]'s `features`: the supervisor understands [`ClientMsg::Pause`] and
/// [`ClientMsg::Resume`], and sends [`ServerMsg::Activity`] and `Attached::catch_up`.
pub const FEATURE_PAUSE: &str = "pause";
/// In [`ServerMsg::Welcome`]'s `features`: the frame after a plain `Attached` that carries
/// `cols` and `rows` is a screen snapshot (the session's screen, history and modes as a VT stream
/// that rebuilds them in a terminal just reset), drawn at `Attached::cols` x `rows`. A plain
/// `Attached` without them is followed by the raw scrollback, as from an older supervisor.
pub const FEATURE_SNAPSHOT: &str = "snapshot";
/// In [`ServerMsg::Welcome`]'s `features`: the supervisor understands [`ClientMsg::WatchSignals`]
/// and sends [`ServerMsg::Signals`].
pub const FEATURE_SIGNALS: &str = "signals";
/// In [`ServerMsg::Welcome`]'s `features`: the supervisor keeps sessions, tabs, layout and window
/// placement in its state database across runs, and understands the persistence messages. Not
/// listed yet: the messages come with the state database (Phase 1 plan, Task 4). `SessionInfo::key`
/// does not wait for it.
pub const FEATURE_PERSIST: &str = "persist";

/// OSC 9;4 progress (ConEmu's, which Windows Terminal shows on the taskbar): `state` 0 none, 1
/// normal, 2 error, 3 indeterminate, 4 paused; `value` 0-100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub state: u8,
    pub value: u8,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Supervisor → client text frames. PTY output travels as binary frames (see `frame`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    /// `features`: optional messages this supervisor understands (e.g. [`FEATURE_FOCUS`]). Absent
    /// from older supervisors, so a client must not send such a message unless it is listed.
    Welcome {
        supervisor_version: String,
        #[serde(default)]
        features: Vec<String>,
    },
    Spawned { session: SessionInfo },
    Sessions { sessions: Vec<SessionInfo> },
    /// The reply to an attach, or an unsolicited resync. The next output frame for the session is
    /// always the replay of its scrollback (header-only when the scrollback is empty).
    /// `kitty_flags`: the session's kitty keyboard flags as of the end of that replay (see
    /// [`FEATURE_KITTY`]); absent from older supervisors, which track none (0).
    /// `catch_up` (only after a [`ClientMsg::Resume`], and sent only when true): do not reset the
    /// terminal; the frame that follows brings it from where this connection's output of the
    /// session left it to now (today the output it missed), to be written as is. Without it, the
    /// terminal is reset and the frame rebuilds it from nothing (today the scrollback). Either
    /// frame's queries are never the client's to answer.
    /// `cols` and `rows` (only from a supervisor that lists [`FEATURE_SNAPSHOT`], both or neither,
    /// never with `catch_up`): the frame is a snapshot taken at that size. Reset, size the terminal
    /// to it, write the frame, then fit (and send `resize` if the size differs).
    Attached {
        session: SessionInfo,
        #[serde(default)]
        kitty_flags: u8,
        #[serde(default, skip_serializing_if = "is_false")]
        catch_up: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cols: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<u16>,
    },
    /// The session's kitty keyboard flags changed (an app pushed, popped or set them, switched
    /// screens, or reset the terminal). Sent in the session's stream exactly where its output
    /// changed them: the output frame before it ends with the sequence that did. Only to a client
    /// attached to the session; see [`FEATURE_KITTY`].
    Kitty { session_id: SessionId, flags: u8 },
    /// A paused session (see [`ClientMsg::Pause`]) wrote output: sent once per pause, at its first
    /// output after it, so a hidden tab can show it has something new.
    Activity { session_id: SessionId },
    Exited { session_id: SessionId, exit_code: Option<u32> },
    Error { message: String },
    /// What the session's output tells about it, as of now (only to a connection that sent
    /// [`ClientMsg::WatchSignals`]), each value settled: it held for 300 ms with nothing contrary
    /// after it. At most 4 a second per session, and none while nothing changes. Every message
    /// carries all that is known, not only what changed. A change of the title's spinner glyph
    /// alone (the same text after another glyph, nothing else changed, no bell) is sent at most
    /// once a second, and only for the session the connection names with [`ClientMsg::Focus`];
    /// for any other session it is not sent, until that session is named.
    /// `title`: the terminal title (OSC 0 / OSC 2), absent while the program has set none.
    /// `cursor_hidden`: the cursor is hidden (DECTCEM reset), absent means shown.
    /// `progress`: the last OSC 9;4, absent if there has been none.
    /// `bell`: a bell (BEL outside a string) or a notification (OSC 9, OSC 777 notify, OSC 99)
    /// came since the previous message; sent only when true.
    Signals {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default)]
        cursor_hidden: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<Progress>,
        #[serde(default, skip_serializing_if = "is_false")]
        bell: bool,
    },
}
