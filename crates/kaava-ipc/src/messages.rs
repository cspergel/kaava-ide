use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub type SessionId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    Claude,
    Shell,
    /// A program this build doesn't know (a newer supervisor's tab, or a newer client's `spawn`):
    /// the message carrying it still parses, and the tab is shown as neither Claude nor a shell
    /// (crate docs, "Forward compatibility"). Never sent by this build; a `spawn` of it is refused.
    #[serde(other)]
    Unknown,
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
    /// Present only on a session restored from the state database ([`FEATURE_PERSIST`]): one that
    /// ended in an earlier supervisor run, or ended in this one and was kept for its tab. It has no
    /// process (`alive` is false). Sent only to a connection that sent [`ClientMsg::LoadState`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored: Option<Restored>,
    /// Sent only as `false` ([`FEATURE_PERSIST`]): this session's screen is never saved ("Don't save
    /// this tab's screen"). Absent: it is (or the supervisor keeps no state).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_screen: Option<bool>,
    /// An isolated session's worktree ([`FEATURE_WORKTREE`]): a Claude tab started as
    /// `claude --worktree <name>`, working in its own copy. Absent for every other session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    /// Sent only as `true` ([`crate::FEATURE_INTERRUPT`]): Kaava holds its messages (Hold; the
    /// radar plan, Task 6) until the user releases it. Absent: it doesn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
    /// The launch profile it started with ([`crate::FEATURE_PROFILES`]), by id and its name then.
    /// Absent: "Your environment", the user's own, nothing added (and from an older supervisor).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<crate::TabProfile>,
    /// ([`crate::FEATURE_PHONE_START`]) It was started or resumed from a phone: "Started from phone
    /// (device)". Absent for every other tab (and from an older supervisor). Boxed: rare, and every
    /// queued message is the size of the largest (the wire is the same).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_from: Option<Box<crate::phone_start::StartedFrom>>,
    /// The agent CLI its tab runs, when it is not Claude Code ([`crate::FEATURE_AGENTS`]):
    /// `"codex"` or `"grok"`, with `program` then `shell` (AP14: an old client sees a shell). Absent: Claude
    /// (`program: claude`), or a shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// An isolated session's worktree ([`SessionInfo::worktree`]), as Claude Code makes it:
/// `.claude/worktrees/<name>/` at the repository's root, on the branch `worktree-<name>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    pub name: String,
    pub branch: String,
}

/// What is known of a restored session ([`SessionInfo::restored`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restored {
    /// When its screen was last saved (Unix ms); absent if it never was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<u64>,
    /// What there is of its last screen.
    pub screen: SavedScreen,
    /// It was still running when an earlier supervisor run ended (a crash, a kill, a reboot):
    /// it did not exit by itself, and has no exit code.
    #[serde(default)]
    pub lost: bool,
}

/// A Claude tab's link to its conversation (Phase 1 plan, Task 10), as Claude's own pid file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// Started; its pid file not read yet (or the trust dialog shows).
    Pending,
    /// Linked to `conversation_id`.
    Linked,
    /// No pid file of its own 10 s after it reached its prompt: Resume can't name its conversation.
    NotLinked,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// A tab's link, as [`ServerMsg::Link`] sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentLink {
    pub state: LinkState,
    /// The conversation (Claude's `sessionId`), when linked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    /// The folder Claude last recorded for it, spelled as recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
}

/// The recovery brief of a Claude tab (Phase 1 plan, Task 12; C§7): what its conversation was doing
/// when it ended, read from its transcript (capped: nothing else of the transcript is kept, D11),
/// and what git says changed since the tab started. Every item is left out when it can't be found,
/// never guessed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Brief {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    /// A transcript was found (false: no conversation was saved; the git part and the screen are
    /// all there is).
    #[serde(default)]
    pub saved: bool,
    /// The last thing the user asked (500 characters at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_prompt: Option<String>,
    /// The last text Claude wrote (500 characters at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reply: Option<String>,
    /// The tool call it was in when it ended: its name and command or file (200 characters at
    /// most), "interrupted: outcome unknown".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_flight: Option<String>,
    /// Files its Write, Edit, MultiEdit and NotebookEdit calls touched (100 at most). Shell commands'
    /// changes are git's to tell.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// The files are from this time on (the transcript was longer than was read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_since: Option<String>,
    /// Background work launched and never finished ("was still running, lost").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<String>,
    /// "compacted at <time> (<trigger>)".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compacted: Option<String>,
    /// Lines of the transcript that could not be read.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unreadable: u32,
    /// The commit a `--worktree` session started from (its git base).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitBrief>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// The git part of a brief: read-only, at the time it is asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitBrief {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_then: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_now: Option<String>,
    /// `log <base>..HEAD`: 20 subjects at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
    /// `diff --stat <base>`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diff_stat: Vec<String>,
    /// `status --porcelain=v2`: 50 lines at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status: Vec<String>,
}

/// What a Resume runs (Phase 1 plan, Task 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResumeMode {
    /// The tab's own conversation (`claude --resume <id>`).
    Resume,
    /// A new conversation from it, when another process holds it (`--fork-session`).
    Fork,
    /// Claude's own picker, for a tab that is not linked (`claude --resume`).
    Choose,
}

/// Why a conversation is not resumed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResumeRefusal {
    /// Not linked: the UI offers Choose conversation….
    NotLinked,
    /// Nothing to resume: the session never got a prompt.
    NoTranscript,
    /// A Kaava tab runs it (`live_session`): Open its tab.
    LiveHere,
    /// Another terminal runs it: Fork instead.
    LiveElsewhere,
    /// The folder it would resume in (`folder`) is gone.
    FolderMissing,
    /// The launch profile it started with is gone ([`crate::FEATURE_PROFILES`]; AP7): Resume with
    /// another one (`resume_agent`'s `profile`), never silently without it. Sent only for a tab
    /// that started with a profile, so a client without the feature never sees it.
    ProfileGone,
}

/// What there is of a restored session's last screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedScreen {
    /// Saved, and it opens.
    Saved,
    /// Never saved.
    None,
    /// Not saved: saving was off for the session ("don't save this tab's screen").
    Off,
    /// Removed at expiry (or cleared).
    Expired,
    /// Saved under a key that will not unwrap (another Windows sign-in, a reset password).
    Unreadable,
    /// Saved, but changed or cut short since.
    Damaged,
    /// A value this build doesn't know (a newer supervisor's): the message carrying it still
    /// parses, and the value is shown as not known, never guessed (crate docs, "Forward
    /// compatibility"). Never sent by this build.
    #[serde(other)]
    Unknown,
}

/// What a relaunch brings back (the `restore_mode` setting).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestoreMode {
    /// A fresh Claude tab, as before persistence.
    Nothing,
    /// The tabs and the layout, with no screens.
    Tabs,
    /// The tabs, the layout and each tab's last screen.
    TabsAndScreens,
}

/// A client window's placement: its last normal (not maximized) rectangle in physical pixels, its
/// monitor's DPI then, and whether it was maximized.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlacement {
    /// The monitor's name, as the client knows it (absent if unknown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    pub x: i32,
    pub y: i32,
    /// At least 1.
    pub width: u32,
    /// At least 1.
    pub height: u32,
    /// The monitor's DPI (96 is 100 %), from 24 to 1920.
    pub dpi: u32,
    pub maximized: bool,
}

/// One tab of a client window, in [`ClientMsg::SaveLayout`] and [`ServerMsg::State`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabRecord {
    /// Its place in the window's tab order, from 0; no two tabs share one.
    pub position: u32,
    /// Its session's key ([`SessionInfo::key`]).
    pub session_key: String,
    /// Its project's folder, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

/// Client → supervisor, sent as WebSocket text frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    /// `role` ([`crate::FEATURE_BRIDGE_ROLE`]; the phone companion plan, §2.9): absent for every
    /// client but `kaava-bridge`, which says [`crate::Role::Bridge`]. That turns on the bridge's
    /// allow-list ([`crate::bridge::rule`]) for the connection: anything else is answered `error`
    /// [`crate::NOT_ALLOWED_FOR_ROLE`], and nothing happens.
    Hello {
        token: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<crate::bridge::Role>,
    },
    /// `cols` x `rows`: at most 1000 x 500 (larger is clamped to it); 0 of either is refused
    /// (`error` "bad size ..."). The supervisor's `session::session_size`.
    /// `profile` ([`crate::FEATURE_PROFILES`]): the launch profile's id, or
    /// [`crate::YOUR_ENVIRONMENT`]; absent, the project's default for `cwd` (none: the user's own
    /// environment). A profile changes the tab's environment only, never its program or arguments.
    /// `command` ([`crate::FEATURE_SHELL_COMMAND`]): with `program: shell` only, the program the tab
    /// runs instead of PowerShell and its arguments, each passed as one (never a string to split);
    /// from a shell profile the user picked. Refused (`error`) with `claude`, for a program that is
    /// Claude Code, a batch file, or one not found. Absent: exactly as before.
    Spawn {
        program: Program,
        cwd: Option<String>,
        cols: u16,
        rows: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        // Boxed: it would make every `ClientMsg` (and the phone's `act`, which holds one) larger.
        command: Option<Box<crate::ShellCommand>>,
    },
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
    /// Optional ([`FEATURE_PERSIST`]): the saved state of `client` (`desktop`, or `native` for
    /// kaava-native: 1-32 of `a-z`, `0-9`, `-`, `_`), answered by [`ServerMsg::State`]. It also
    /// opts this connection in to restored sessions: from now on its `sessions` lists include them
    /// ([`SessionInfo::restored`]); other connections never see them.
    LoadState { client: String },
    /// Optional ([`FEATURE_PERSIST`]): `client`'s window placement. No reply.
    SaveWindow { client: String, placement: WindowPlacement },
    /// Optional ([`FEATURE_PERSIST`]): `client`'s tabs, in order, and its layout (its own JSON, at
    /// most 64 KiB: the split, the preset, panel sizes), saved together in one transaction. A tab
    /// whose session the supervisor does not know is left out. No reply.
    SaveLayout { client: String, tabs: Vec<TabRecord>, layout: serde_json::Value },
    /// Optional ([`FEATURE_PERSIST`]): one setting, from an allow-list (`restore_mode`,
    /// `retention_days`, `theme`, `ambient`, `terminal_colours`, `recent_folders`, `tour_seen`: the
    /// first-run tour was dismissed; `quit_note`: `due` or `seen`, Quit Kaava's one-time note). No reply; an
    /// unknown key or a bad value is an `error`, and changes nothing.
    SetSetting { key: String, value: String },
    /// Optional ([`FEATURE_PERSIST`]): save every session's screen that changed since its last
    /// save, now (Windows is ending the session, or the window closes). Answered by
    /// [`ServerMsg::Flushed`] once they are written.
    Flush,
    /// Optional ([`FEATURE_PERSIST`]): this session's screen is saved (`on`), or never ("Don't save
    /// this tab's screen": its saved screen is deleted at once). No reply.
    SetSaveScreen { session_id: SessionId, on: bool },
    /// Optional ([`FEATURE_PERSIST`]): the default for new sessions in the project of folder `path`.
    /// Sessions that exist keep their own. No reply.
    SetProjectSaveScreens { path: String, on: bool },
    /// Optional ([`FEATURE_PERSIST`]): deletes one session's saved screen (`session_id`), or every
    /// saved screen, title, command line and brief and every key (none): really deleted (the
    /// database's pages zeroed, its WAL truncated). Answered by [`ServerMsg::Cleared`].
    ClearSaved {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<SessionId>,
    },
    /// Optional ([`FEATURE_PERSIST`]): continues a restored shell under its saved screen (as
    /// Windows Terminal restores a pane): a new shell in its folder (the profile folder if that is
    /// gone), the same session id and key, its old screen above the new prompt, under the marker
    /// line. Answered by `spawned`.
    Reopen { session_id: SessionId },
    /// Optional ([`FEATURE_AGENT_LINK`]): from now on, every change of a Claude tab's link
    /// ([`ServerMsg::Link`]); at once, every link known (restored tabs' too).
    WatchLinks,
    // ---- The hook feed (M8, FEATURE_HOOKS; crates/kaava-ipc/src/hooks.rs) ----
    /// Optional ([`FEATURE_HOOKS`]): from now on, each tab's hook state ([`ServerMsg::Hook`]), at
    /// once for each tab that has one, then on each change (4 a second at most per tab).
    WatchHooks,
    /// Optional ([`FEATURE_HOOKS`]): agent `agent`'s result in session `session_id` (none: the
    /// lead's), from the supervisor's memory. Answered by [`ServerMsg::AgentReport`], to this
    /// connection only.
    AgentReport {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    /// Optional ([`FEATURE_HOOKS`]): the whole input of open request `ask` in session
    /// `session_id` (a command, 2 KB at most). Answered by [`ServerMsg::AskDetail`], to this
    /// connection only; no text once the request closed.
    AskDetail { session_id: SessionId, ask: u64 },
    /// Optional ([`FEATURE_HOOKS`]): the intake's status. Answered by [`ServerMsg::HooksStatus`],
    /// and again to [`ClientMsg::WatchHooks`] connections when it changes.
    HooksStatus,
    /// Optional ([`FEATURE_HOOKS`]): runs the shipped forwarder once with a made-up event.
    /// Answered by [`ServerMsg::HooksTest`].
    HooksTest,
    // ---- Missions (FEATURE_MISSIONS; crates/kaava-ipc/src/missions.rs) ----
    /// Optional ([`crate::missions::FEATURE_MISSIONS`]): every mission at once
    /// ([`ServerMsg::Mission`] each), then each change, and [`ServerMsg::MissionGone`].
    WatchMissions,
    /// Optional ([`crate::missions::FEATURE_MISSIONS`]): the user's own title (60 characters).
    RenameMission { id: u32, title: String },
    /// Optional ([`crate::missions::FEATURE_MISSIONS`]): mission `from` joins `into`.
    MergeMissions { from: u32, into: u32 },
    /// Optional ([`crate::missions::FEATURE_MISSIONS`]): session `session_id`'s open turn (or its
    /// next) starts a mission of its own ("New mission from here", or a pin).
    SplitMission { session_id: SessionId },
    /// Optional ([`crate::cards::FEATURE_CARDS`]): every finished agent's result card
    /// ([`ServerMsg::Card`] each), then each one made. The desktop's alone.
    WatchCards,
    /// Optional ([`FEATURE_AGENT_LINK`]): whether session `session_id`'s conversation may be
    /// resumed. Answered by `resume_ready` or `resume_refused`.
    ResumeCheck { session_id: SessionId },
    /// Optional ([`FEATURE_AGENT_LINK`]): resumes it in a fresh tab, the checks run again first.
    /// `folder`: the tab's own start folder, when the check said its folder is gone. Answered by
    /// `resumed` or `resume_refused`.
    ResumeAgent {
        session_id: SessionId,
        mode: ResumeMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
        /// ([`crate::FEATURE_PROFILES`]) The profile to resume with instead of the tab's own (an id,
        /// or [`crate::YOUR_ENVIRONMENT`]): the user's choice after `profile_gone`. Absent: the tab's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// ([`crate::FEATURE_CONVERSATIONS`]) The conversation picked in Kaava's picker instead of
        /// the tab's own link (a UUID with a transcript; the same checks). Absent: the tab's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conversation: Option<String>,
    },
    /// Optional ([`FEATURE_WORKTREE`]): a new isolated Claude session ("New isolated session"):
    /// `claude --worktree <worktree name>` in `cwd`, the project's folder, which must be in a git
    /// repository. The name is `kaava-s<NN>-<name>` (`name`, the user's words for it, made a slug;
    /// absent or empty: `kaava-s<NN>`), never one a worktree or branch already has. Answered by
    /// `spawned` (with [`SessionInfo::worktree`]), then `worktree_ignore` if the repository's
    /// `.gitignore` does not cover Claude Code's worktrees; or an `error` naming why not.
    SpawnIsolated {
        cwd: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        cols: u16,
        rows: u16,
        /// ([`crate::FEATURE_PROFILES`]) As [`ClientMsg::Spawn`]'s.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    /// Optional ([`FEATURE_WORKTREE`]): the user's answer to `worktree_ignore` for the repository
    /// at `path`: `add` puts `.claude/worktrees/` in its `.gitignore`; no means never asked again
    /// for it (and its `?? .claude/` is left out of Kaava's own status). No reply.
    IgnoreWorktrees { path: String, add: bool },
    /// Optional ([`FEATURE_AGENT_LINK`]): session `session_id`'s recovery brief. Answered by `brief`.
    Brief { session_id: SessionId },
    // ---- The Spy (the Spy plan, Task 4) ----
    /// Optional ([`crate::FEATURE_SPY`]): from now on, [`ServerMsg::Spy`] for every linked agent
    /// session: at once for each known, then on each change, at most 4 a second per session, none
    /// while nothing changes. Every message carries all that is known. No reply but those.
    WatchSpy,
    /// Optional ([`crate::FEATURE_SPY`]): child `child`'s last 8 tool calls (for its detail
    /// popover), answered by [`ServerMsg::SpyDetail`]. Memory only.
    SpyDetail { session_id: SessionId, child: String },

    // ---- Repo watching ([`crate::FEATURE_REPO`]; crates/kaava-ipc/src/repo.rs) ----
    /// Optional ([`crate::FEATURE_REPO`]): watch the repository of folder `path` (a tab's folder)
    /// for this connection: [`ServerMsg::Repo`] at once (from what the supervisor already knows,
    /// when it does: never a git run on this path) and on each change, until `unwatch_repo`. One
    /// watch per worktree is shared by every folder in it and every client. At most
    /// [`crate::MAX_WATCHED_REPOS`] folders per connection. No other reply.
    WatchRepo { path: String },
    /// Optional ([`crate::FEATURE_REPO`]): stop watching folder `path` for this connection. No reply.
    UnwatchRepo { path: String },
    /// Optional ([`crate::FEATURE_REPO`]): what this client shows. `shown`: the folder of the tab
    /// shown, whose repository is checked most often (its safety poll: 60 s; others 5 min).
    /// `minimized`: the window is minimized or hidden: no status runs and no polls for its
    /// watches until it is shown again, then a catch-up. No reply.
    RepoView {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shown: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        minimized: bool,
    },

    // ---- The review ([`crate::FEATURE_REVIEW`]; crates/kaava-ipc/src/review.rs) ----
    /// Optional ([`crate::FEATURE_REVIEW`]): session `session_id`'s card is open: its review,
    /// [`ServerMsg::Review`], at once and again on each change while it stays open (at most 2 a
    /// second), until `review_close`. Read-only: git through `git.rs`, the transcript read.
    ReviewOpen { session_id: SessionId },
    /// Optional ([`crate::FEATURE_REVIEW`]): the card closed. No reply.
    ReviewClose { session_id: SessionId },
    /// Optional ([`crate::FEATURE_REVIEW`]): the user reviewed session `session_id`'s work up to
    /// now: Kaava's own mark (a checkpoint; the next review starts here). It runs no git and
    /// touches no file but `state.db`; it never commits, merges or pushes. Answered by
    /// [`ServerMsg::Reviewed`] (and a [`ServerMsg::ReviewMark`] to every watcher).
    ///
    /// `seen_to` (the phone companion plan, §4.1): the `window.to_at` of the review the user saw.
    /// When given, the Approve is refused ([`ServerMsg::ReviewRefused`] `stale`) if the transcript
    /// has grown since that review was built, or `unknown` if no such review was built for the
    /// session in this run. Required from the bridge's role; optional (absent: as before) for
    /// every other client.
    ReviewApprove {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen_to: Option<u64>,
    },
    /// Optional ([`crate::FEATURE_REVIEW`]): from now on, [`ServerMsg::ReviewMark`] for every agent
    /// session: at once for each known, then on each change. Once per connection.
    WatchReviews,
    // ---- The collision radar ([`crate::FEATURE_COLLISIONS`]; crates/kaava-ipc/src/radar.rs) ----
    /// Optional ([`crate::FEATURE_COLLISIONS`]): from now on, [`ServerMsg::Collision`] for each
    /// collision new or changed (at once for every one shown now) and
    /// [`ServerMsg::CollisionCleared`] for each one gone, at most 2 rounds a second in all, none
    /// while nothing changes. Once per connection; no other reply.
    WatchCollisions,
    /// Optional ([`crate::FEATURE_COLLISIONS`]): dismisses collision `id` (Not now): cleared
    /// (`dismissed`) until either side edits one of its files again. An id not shown is ignored.
    CollisionDismiss { id: String },
    /// Optional ([`crate::FEATURE_COLLISIONS`]): the files session `session_id`'s agents edited
    /// since each was last clean, answered by [`ServerMsg::TouchedFiles`]. Memory only.
    TouchedFiles { session_id: SessionId },
    // ---- Peek ([`crate::FEATURE_PEEK`]; crates/kaava-ipc/src/peek.rs; the Spy plan, Task 6) ----
    /// Optional ([`crate::FEATURE_PEEK`]): send this connection [`ServerMsg::Peek`] for session
    /// `session_id`: one at once, then one whenever its output moved since the last, at most `fps`
    /// a second (1 to [`crate::MAX_PEEK_FPS`]), none while it is quiet, until `peek_stop`. A second
    /// start of the same session changes its `fps` (and sends one at once). At most
    /// [`crate::MAX_PEEKS`] sessions per connection: a start past that is an `error`.
    PeekStart { session_id: SessionId, fps: u8 },
    /// Optional ([`crate::FEATURE_PEEK`]): no more `peek` for session `session_id` (a frame already
    /// on its way may still arrive). No reply.
    PeekStop { session_id: SessionId },
    // ---- The composer (the controller plan, M1.1; [`crate::FEATURE_COMPOSE`]; compose.rs) ----
    /// Optional ([`crate::FEATURE_COMPOSE`]): type `text` into each session of `to` (1 to
    /// [`crate::MAX_RECIPIENTS`], repeats ignored), exactly as given: a bracketed paste of it
    /// (`ESC[200~`, the text with each newline a CR, `ESC[201~`), then Enter (`CR`), and nothing
    /// else. Each recipient is checked first, under its session's lock and atomically with the
    /// write (MC2); one that fails a check is never typed into. `hold`: a Working recipient's
    /// message waits in the supervisor and is typed at its next settled Idle, after every check
    /// again (MC3); without it, a Working recipient is typed into at once (Claude queues it: "Send
    /// now"). `id`: the client's name for the message (1 to [`crate::MAX_COMPOSE_ID`] of `A-Z a-z
    /// 0-9 - _ .`), in each of its receipts. Answered by one [`ServerMsg::Receipt`] per recipient
    /// now, and more as each moves on. A bad message (no recipient, an empty or too long text, a
    /// control character other than a tab or a newline, a bad id) is an `error`, and nothing is
    /// typed anywhere.
    Compose { id: String, to: Vec<SessionId>, text: String, hold: bool },
    /// Optional ([`crate::FEATURE_COMPOSE`]): cancel message `id`'s copy held for `session_id`.
    /// Answered by its `receipt` `cancelled`; nothing if no such copy is held (it was typed or
    /// ended meanwhile: its receipt says so).
    CancelHeld { id: String, session_id: SessionId },
    /// Optional ([`crate::FEATURE_COMPOSE`]): "Send now" for message `id`'s copy held for
    /// `session_id`: it no longer waits for the turn to end. It is typed at once if every check
    /// passes with Working allowed (`receipt` `sent`), else it stays held. Nothing if none is held.
    SendHeld { id: String, session_id: SessionId },
    // ---- The timeline (the review cards plan, §4; [`crate::FEATURE_TIMELINE`]; timeline.rs) ----
    /// Optional ([`crate::FEATURE_TIMELINE`]): session `session_id`'s timeline is shown (its review
    /// card is open): [`ServerMsg::Timeline`] at once, then [`ServerMsg::TimelineEvent`] for each
    /// frame or git point stored while it stays open, until `timeline_close`. Read from `state.db`:
    /// no git run, no transcript read.
    TimelineOpen { session_id: SessionId },
    /// Optional ([`crate::FEATURE_TIMELINE`]): frame `frame` and git point `git` of session
    /// `session_id` (the `ref`s of its events; either may be left out). Answered by
    /// [`ServerMsg::TimelineAt`].
    TimelineAt {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git: Option<u64>,
    },
    /// Optional ([`crate::FEATURE_TIMELINE`]): the timeline is no longer shown. No reply.
    TimelineClose { session_id: SessionId },
    // ---- The quota forecaster ([`crate::FEATURE_USAGE`]; crates/kaava-ipc/src/usage.rs) ----
    /// Optional ([`crate::FEATURE_USAGE`]): from now on, [`ServerMsg::Usage`] on each change (at
    /// most one a second, none while nothing changes), and one at once, the model run now. Sent
    /// again (when the usage popover opens), it is answered by a fresh `usage` as of then.
    WatchUsage,
    /// Optional ([`crate::FEATURE_USAGE`]): one setting of [`crate::USAGE_SETTINGS`] (`value` ""
    /// clears a ceiling). Answered by a `usage` to every watcher; a key not listed, or a value out
    /// of range, is an `error`.
    SetUsageSetting { key: String, value: String },
    /// Optional ([`crate::FEATURE_USAGE`]): the status-line line the user may add to their own
    /// Claude settings, answered by [`ServerMsg::StatuslineSnippet`]. Kaava reads the settings to
    /// show the user's own status line in it, and never writes them.
    StatuslineSnippet,
    // ---- The Build Map's plan (the controller plan, M1.5; [`crate::FEATURE_PLAN`]; plan.rs) ----
    /// Optional ([`crate::FEATURE_PLAN`]): watch the plan file of project folder `path`
    /// (`docs/BUILD-PLAN.md`, else `docs/BUILD-PLAN.json`), read-only. Answered by
    /// [`ServerMsg::Plan`] once it is read, and again at each change. At most
    /// [`crate::plan::MAX_WATCHED_PLANS`] folders per connection (past that: an `error`).
    WatchPlan { path: String },
    /// Optional ([`crate::FEATURE_PLAN`]): no more `plan` for folder `path`. No reply.
    UnwatchPlan { path: String },
    /// Optional ([`crate::FEATURE_PLAN`]): the version of folder `path`'s plan seen at `at` (one of
    /// [`ServerMsg::Plan`]'s `versions`). Answered by [`ServerMsg::PlanVersion`]. With `rev`
    /// ([`crate::plan::FEATURE_PLAN_HISTORY`]): the git version of that commit (one of
    /// [`ServerMsg::PlanHistory`]'s, `at` its time), read from the history already read.
    PlanVersion {
        path: String,
        at: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rev: Option<String>,
    },
    // ---- The Build Map's timeline, evidence and sources (the controller plan, M2.6-M2.8; plan.rs) ----
    /// Optional ([`crate::plan::FEATURE_PLAN_HISTORY`]): the timeline's versions of folder `path`'s
    /// plan (a folder it watches): the seen ones and the plan file's git history (at most
    /// [`crate::plan::HISTORY_GIT_MAX`] commits, read once). Answered by [`ServerMsg::PlanHistory`].
    PlanHistory { path: String },
    /// Optional ([`crate::plan::FEATURE_PLAN_FILES`]): the files the commits naming task `task` of
    /// folder `path`'s plan changed. Answered by [`ServerMsg::PlanTaskFiles`].
    PlanTaskFiles { path: String, task: String },
    /// Optional ([`crate::plan::FEATURE_PLAN_SOURCE`]): what folder `path`'s Build Map reads from
    /// now on (kept per folder). Answered by a `plan` to its watchers.
    SetPlanSource { path: String, source: crate::plan::PlanSource },
    /// Optional ([`crate::plan::FEATURE_PLAN_SURVEY`]): which common planning files project folder
    /// `path` (absolute) already has, read-only: names and sizes, every read capped. Answered by
    /// [`ServerMsg::PlanSurvey`].
    PlanSurvey { path: String },
    // ---- The radar's actions (docs/plans/2026-11-27-collision-radar.md, Task 6; actions.rs) ----
    /// Optional ([`crate::FEATURE_INTERRUPT`]): Esc (exactly one byte, `0x1b`) into session
    /// `session_id`, only if it is a linked Claude tab, running and settled Working, checked under
    /// its session's lock with the write. Answered by [`ServerMsg::Interrupted`] or
    /// [`ServerMsg::InterruptRefused`]; nothing is typed for a refusal.
    Interrupt { session_id: SessionId },
    /// Optional ([`crate::FEATURE_INTERRUPT`]): Hold (`on`) or Release session `session_id`'s
    /// messages: while held, every composer message to it waits in the supervisor (`on_hold`), and
    /// a release checks a waiting one again at once. Its agent and the user's own keys are not
    /// affected. No reply; [`SessionInfo::held`] carries it. An unknown session is an `error`.
    SetHold { session_id: SessionId, on: bool },
    // ---- The radar's Isolate (docs/plans/2026-11-27-collision-radar.md, Task 7; actions.rs) ----
    /// Optional ([`crate::FEATURE_ISOLATE`]): the plan to isolate session `session_id` (the
    /// preview): [`ServerMsg::IsolatePlan`], or [`ServerMsg::IsolateRefused`] with why. Starts
    /// nothing and types nothing.
    IsolateCheck { session_id: SessionId },
    /// Optional ([`crate::FEATURE_ISOLATE`]): isolate session `session_id` by plan `plan_id` (the
    /// latest `isolate_plan` for it), the new session's first message `prompt` exactly as the
    /// user left it. Rung 3: `spawned` (a fresh `claude --worktree <name>`), `isolate_pending`, the
    /// prompt's receipts (id `isolate-<plan_id>`: held until the new tab is linked and Idle), then
    /// [`ServerMsg::Isolated`] once its link is seen in its worktree. Refused (`stale`) if the plan
    /// isn't the latest or its name was taken since; nothing starts for a refusal. A prompt the
    /// composer would refuse is an `error`.
    Isolate { session_id: SessionId, plan_id: String, prompt: String },
    // ---- The timelines' switches (the review cards plan, RV10; [`crate::FEATURE_TIMELINE`]) ----
    /// Optional ([`crate::FEATURE_TIMELINE`]): what the timelines take now, how long they are kept,
    /// and whether the project of folder `path` keeps them for its agent tabs and its shell tabs.
    /// Answered by [`ServerMsg::TimelineKeeps`]. A folder at most [`crate::MAX_KEEPS_PATH`] bytes.
    TimelineKeeps { path: String },
    /// Optional ([`crate::FEATURE_TIMELINE`]): the project of folder `path` keeps timelines for its
    /// agent tabs (`agents`) and its shell tabs (`shells`). Answered by
    /// [`ServerMsg::TimelineKeeps`]. A frame is written only if its project keeps it when it is
    /// written: off holds for its live tabs at once; on, for the tabs started after.
    SetTimelineKeeps { path: String, agents: bool, shells: bool },
    // ---- Project binders (docs/plans/2026-11-27-project-binders.md, §4; [`crate::FEATURE_BINDERS`]; binders.rs) ----
    /// Optional ([`crate::FEATURE_BINDERS`]): from now on, [`ServerMsg::Binders`] and
    /// [`ServerMsg::Membership`], at once and on each change. Once per connection: a later one is
    /// answered with the whole state again, not watched twice.
    WatchBinders,
    /// Optional ([`crate::FEATURE_BINDERS`]): makes (`id` absent) or changes binder `id`: its
    /// folders in order (`roots`, 1 to 16; `primary` puts one of them first), its name (absent
    /// keeps it, `""` clears it). `move` ("Move it here"): a folder that is another binder's root
    /// leaves it. Answered by [`ServerMsg::BinderSaved`] or [`ServerMsg::BinderRefused`].
    SaveBinder {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        roots: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        primary: Option<String>,
        #[serde(default, rename = "move", skip_serializing_if = "is_false")]
        take: bool,
    },
    /// Optional ([`crate::FEATURE_BINDERS`]): opens or closes binder `id`. Opening answers
    /// [`ServerMsg::BinderState`]; closing saves its screens first, releases its watches and
    /// answers [`ServerMsg::BinderClosed`]. Closing ends nothing: the client ends a tab first if
    /// the user chose to.
    SetBinderOpen { id: String, open: bool },
    /// Optional ([`crate::FEATURE_BINDERS`]): session `session_id`'s tab is in binder `binder_id`
    /// from now on (PB3's rule 1), whatever its folder. Answered by a [`ServerMsg::Membership`]
    /// entry, or [`ServerMsg::BinderRefused`] `unknown`.
    MoveTab { session_id: SessionId, binder_id: String },
    /// Optional ([`crate::FEATURE_BINDERS`]): forgets binder `id` (the record and its ended tabs;
    /// no file is touched). Answered by [`ServerMsg::BinderForgotten`], or refused `live_tab`.
    ForgetBinder { id: String },
    /// Optional ([`crate::FEATURE_BINDERS`]): [`ServerMsg::Worktrees`] for binder `binder_id` at
    /// once and on each change, until [`ClientMsg::UnwatchWorktrees`].
    WatchWorktrees { binder_id: String },
    /// Optional ([`crate::FEATURE_BINDERS`]): no more `worktrees` for binder `binder_id`. No reply.
    UnwatchWorktrees { binder_id: String },
    // ---- Launch profiles and the key store (the adapters plan, §4; FEATURE_PROFILES) ----
    /// Optional ([`crate::FEATURE_PROFILES`]): answered by [`ServerMsg::Profiles`].
    Profiles,
    /// Optional: saves a profile (a new one with an empty `id`), validated first. Answered by
    /// [`ServerMsg::ProfileSaved`] then `profiles`, or [`ServerMsg::ProfileRefused`].
    ProfileSave { profile: crate::Profile },
    /// Optional: deletes profile `id`. Tabs that started with it keep their environment; their
    /// Resume asks for another. Answered by `profiles`.
    ProfileDelete { id: String },
    /// Optional: the default profile of the project in folder `project` (`profile_id` absent: none).
    /// Answered by `profiles`.
    ProjectProfile {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile_id: Option<String>,
    },
    /// Optional: a new key in the key store, sent once and never sent back (AP10). Answered by
    /// [`ServerMsg::SecretSaved`] (its id and name only) then `profiles`, or `profile_refused`.
    SecretSet { name: String, value: crate::profiles::SecretText },
    /// Optional: deletes key `id`. Answered by `profiles`.
    SecretDelete { id: i64 },
    /// Optional: answered by [`ServerMsg::ProfileTemplates`].
    ProfileTemplates,
    /// Optional (the user's Q15): makes profile `profile_id`'s own folder under Kaava's state folder,
    /// writes template `template_id`'s config there (the text the user was shown), and sets the
    /// profile's folder variable to it. Answered by [`ServerMsg::ProfileFolderMade`] then
    /// `profiles`, or `profile_refused`.
    ProfileFolder { profile_id: String, template_id: String },
    /// Optional ([`crate::FEATURE_SHELL_COMMAND`]): the shell profiles Kaava suggests, from Windows
    /// Terminal's settings (read only) and the shells installed. Answered by
    /// [`ServerMsg::ShellSuggestions`]. Nothing is started or saved.
    ShellSuggestions,
    // ---- A project's model and effort (the adapters plan, "Decided 2026-11-27"; FEATURE_PROJECT_MODEL) ----
    /// Optional ([`crate::FEATURE_PROJECT_MODEL`]): answered by [`ServerMsg::ProjectModels`]; with
    /// `project`, its entry is there even when nothing is set.
    ProjectModels {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<String>,
    },
    /// Optional: the model and effort new Claude tabs in folder `project` start with, in their
    /// environment (both absent: none). Running tabs keep theirs. Answered by `project_models`, or
    /// [`ServerMsg::ProjectModelRefused`].
    ProjectModelSet {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    /// Optional: the exact change setting `key` to `value` (absent: removing it) would make to the
    /// project's `.claude/settings.local.json`. Nothing is written. Answered by
    /// [`ServerMsg::ClaudeSettingPreview`], or `project_model_refused`.
    ///
    /// With `undo`, the id of the last write Kaava made to that file (one its record says can be
    /// undone), the change is that write's undoing instead, and `value` must be absent: the file's
    /// bytes from before it, exactly; or, for a file that write created, the key removed, and the
    /// file deleted if then it holds only `{}`. Approved and written as any other preview.
    ClaudeSettingPreview {
        project: String,
        key: crate::project_model::ClaudeSettingKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<i64>,
    },
    /// Optional: the user approved the preview `token` names: written exactly as shown, if the
    /// file is still as it was read. Answered by [`ServerMsg::ClaudeSettingWritten`] then
    /// `project_models`, or `project_model_refused`.
    ClaudeSettingWrite { token: String },
    // ---- Agent CLIs beside Claude Code (the adapters plan, §4; FEATURE_AGENTS) ----
    /// Optional ([`crate::FEATURE_AGENTS`]): answered by [`ServerMsg::Agents`].
    Agents,
    /// Optional ([`crate::FEATURE_AGENTS`]): a new tab running agent `agent` (an id from
    /// [`ServerMsg::Agents`]), as [`ClientMsg::Spawn`] (the same size limits and `profile`); the CLI
    /// starts exactly as typed, with no argument but the two below. Answered by [`ServerMsg::Spawned`],
    /// or `error`.
    SpawnAgent {
        agent: String,
        cwd: Option<String>,
        cols: u16,
        rows: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// ([`crate::FEATURE_SPAWN_FIRST`]) Its first message ([`crate::review_ask_ok`], else `error`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// ([`crate::FEATURE_SPAWN_FIRST`]) The model it starts on, by the CLI's own flag
        /// ([`crate::spawn_model_ok`], else `error`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// Optional ([`crate::FEATURE_REVIEW_HELPER`]): a new tab running agent `agent` in folder `cwd`,
    /// **read-only** (its adapter's own flags: the client names none), with `text` as its first
    /// message ([`crate::review_ask_ok`]). Answered as [`ClientMsg::SpawnAgent`].
    SpawnReview {
        agent: String,
        cwd: Option<String>,
        cols: u16,
        rows: u16,
        text: String,
    },
    // ---- A task in its own copy ([`crate::FEATURE_TASK`]; crates/kaava-ipc/src/task.rs) ----
    /// Optional ([`crate::FEATURE_TASK`]): makes a copy of `cwd`'s repository as its files are now, and
    /// starts agent `agent` there with `text` as its first message ([`crate::review_ask_ok`]): an
    /// ordinary session with the agent's usual permissions. Answered by `spawned`, then
    /// [`ServerMsg::TaskStarted`]; or by an `error` saying why not, with no copy left behind.
    SpawnTask {
        agent: String,
        cwd: String,
        cols: u16,
        rows: u16,
        text: String,
    },
    /// Optional ([`crate::FEATURE_TASK`]): what copy `copy` changed, `diff`: with the diff itself.
    /// Answered by [`ServerMsg::TaskLooked`].
    TaskLook {
        copy: String,
        #[serde(default, skip_serializing_if = "is_false")]
        diff: bool,
    },
    /// Optional ([`crate::FEATURE_TASK`]): the user's click: the changes seen at `tree`
    /// ([`crate::TaskChanges::tree`]) go into the project's files, all or none, uncommitted. Answered
    /// by [`ServerMsg::TaskBrought`].
    TaskBring { copy: String, tree: String },
    /// Optional ([`crate::FEATURE_TASK`]): the user's click: the copy's folder goes, and its branch if
    /// it has no commits of its own. Refused while a session runs in it, and while it holds changes not
    /// brought in unless `lose` (the user was told). Answered by [`ServerMsg::TaskRemoved`].
    TaskRemove {
        copy: String,
        #[serde(default, skip_serializing_if = "is_false")]
        lose: bool,
    },
    /// Optional ([`crate::FEATURE_TALK_DESK`]): what changed in session `session_id`'s project since
    /// `since` (the `tree` of an earlier [`crate::Work`]; none: since its last commit), uncommitted and
    /// untracked files too, `diff`: with the diff itself; and how the last test run it started went.
    /// Reads the files; adds objects to the repository, as `git add` would, and nothing else. Answered by
    /// [`ServerMsg::Work`].
    Work {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        diff: bool,
    },
    // ---- Push channels and the trigger feed (the phone companion plan, Part 1; crates/kaava-ipc/src/push.rs) ----
    /// Optional ([`crate::FEATURE_TRIGGERS`]): from now on, [`ServerMsg::Trigger`] for each tab's
    /// Done, Needs you (after 60 s) and Failed. Once per connection: a second one is ignored.
    WatchTriggers,
    /// Optional ([`crate::FEATURE_PUSH`]): answered by [`ServerMsg::PushChannels`], and again on
    /// each change (a status, a save) for this connection from then on.
    PushChannels,
    /// Optional: changes a channel (checked first). Answered by `push_channels`, or
    /// [`ServerMsg::PushRefused`].
    PushSave { channel: crate::push::PushEdit },
    /// Optional: sets (`value`) or removes (absent) one of a channel's keys in the key store, sent
    /// once and never sent back. Answered by `push_channels`, or `push_refused`.
    PushKey {
        kind: crate::push::PushKind,
        slot: crate::push::PushKeySlot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<crate::profiles::SecretText>,
    },
    /// Optional: sends a test message through channel `kind`, which must be on. Answered by
    /// `push_channels` with its new status, or `push_refused`.
    PushTest { kind: crate::push::PushKind },
    // ---- Starting a session from the phone (the phone companion plan, "Decided 2026-11-27: start from phone"; phone_start.rs) ----
    /// Optional ([`crate::FEATURE_PHONE_START`]): answered by [`ServerMsg::StartOptions`] at once,
    /// and again to this connection whenever the setting changes.
    StartOptions,
    /// Optional ([`crate::FEATURE_PHONE_START`]), from the bridge's role only: a new Claude
    /// session in a binder's primary folder. Answered by [`ServerMsg::PhoneStarted`] or
    /// [`ServerMsg::StartRefused`].
    StartSession(crate::phone_start::StartSession),
    /// Optional ([`crate::FEATURE_PHONE_START`]), from the bridge's role only: Phase 1's Resume of
    /// an ended Claude session, exactly `claude --resume <id>`. Answered as
    /// [`ClientMsg::StartSession`].
    ResumeSession(crate::phone_start::ResumeSession),
    // ---- Kaava's own conversation picker (the resume-ux lane; FEATURE_CONVERSATIONS; conversations.rs) ----
    /// Optional ([`crate::FEATURE_CONVERSATIONS`]): project folder `cwd`'s Claude conversations,
    /// read-only. Answered by [`ServerMsg::Conversations`].
    Conversations { cwd: String },
    /// Optional ([`crate::FEATURE_CONVERSATIONS`]): resumes conversation `conversation` of folder
    /// `cwd` in a new tab (a project with no tab to resume from), through Phase 1's Resume checks:
    /// exactly `claude --resume <id>` (Fork: with `--fork-session`; Choose is refused). Answered by
    /// `spawned`, or `resume_refused` with `session_id` 0. `agent` ([`crate::FEATURE_RESUME_IN_AGENT`]):
    /// the agent CLI whose conversation it is (`codex`: `codex resume <id>`); absent: Claude Code's.
    ResumeIn {
        cwd: String,
        conversation: String,
        mode: ResumeMode,
        cols: u16,
        rows: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    // ---- Playbooks and their runs (the controller plan, M2.1-M2.3; FEATURE_PLAYBOOKS; playbooks.rs) ----
    /// Optional ([`crate::FEATURE_PLAYBOOKS`]): answered by [`ServerMsg::Playbooks`] (the
    /// built-ins, then the saved ones).
    Playbooks,
    /// Optional: saves playbook `text` (`kaava.playbook/1` JSON, checked whole: nothing is
    /// half-saved) as `id`, or as a new one. Answered by `playbooks`, or
    /// [`ServerMsg::PlaybookRefused`] with the line. A built-in can't be saved over.
    PlaybookSave {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        text: String,
    },
    /// Optional: deletes saved playbook `id`. Answered by `playbooks`.
    PlaybookDelete { id: String },
    /// Optional: the preview of playbook `playbook_id` (or of `playbook`, a text not saved) in
    /// project folder `project` with goal `goal` and the tabs picked for its `pick` steps.
    /// Answered by [`ServerMsg::RunPlan`], `playbook_refused`, or [`ServerMsg::RunRefused`].
    /// Starts nothing, types nothing.
    RunCheck {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        playbook_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        playbook: Option<String>,
        goal: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        picks: Vec<crate::playbooks::RunPick>,
    },
    /// Optional: starts the run of preview `plan_id`, steps `isolate_steps` each given its own copy
    /// (the shared-copy warning's click). Answered by [`ServerMsg::Run`] or `run_refused`. Types
    /// nothing: the client fills the composer with step 1.
    RunStart {
        plan_id: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        isolate_steps: Vec<String>,
    },
    /// Optional: starts step `step`'s new tabs, exactly `claude` (or `claude --worktree <name>`),
    /// in their folder with their profile. Answered by `spawned` per tab, then `run`; or
    /// `run_refused`.
    RunSpawn {
        run_id: String,
        step: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cols: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<u16>,
    },
    /// Optional: skips step `step` (not sent yet). Answered by `run`, or `run_refused`.
    RunSkip { run_id: String, step: String },
    /// Optional: the steps not yet sent that name tab `from` (only `step`, when named) name tab
    /// `to` instead; or, with `keep`, the retarget question about `from` is answered no. Answered
    /// by `run`, or `run_refused`.
    RunRetarget {
        run_id: String,
        from: SessionId,
        to: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        keep: bool,
    },
    /// Optional: ends run `run_id`. Answered by [`ServerMsg::RunEnded`] to every watcher.
    RunEnd { run_id: String },
    /// Optional: from now on, [`ServerMsg::Run`] at once for each active run and on each change,
    /// and [`ServerMsg::RunEnded`].
    WatchRuns,
    /// Optional (Studio's Describe, "Decided 2026-11-27"): the newest `kaava-playbook` block Claude
    /// wrote in session `session_id` at or after `after` (Unix ms: when the request was sent),
    /// read-only from its transcript. Answered by [`ServerMsg::PlaybookReply`]. Kaava never calls a
    /// model itself: the request went by the user's Enter, as any message.
    PlaybookReply { session_id: SessionId, after: u64 },
    /// Optional (Team Builder's Describe, "Decided 2026-11-27"): the newest `kaava-team` block
    /// Claude wrote in session `session_id` at or after `after`, read-only from its transcript.
    /// Answered by [`ServerMsg::TeamReply`]. As [`ClientMsg::PlaybookReply`], nothing else.
    TeamReply { session_id: SessionId, after: u64 },
    // ---- Pairing a phone (the phone companion plan, §2.2, Task 6; FEATURE_PHONE_PAIR; phone_pair.rs) ----
    /// Optional ([`crate::FEATURE_PHONE_PAIR`]): answered by [`ServerMsg::PhoneDevices`] at once,
    /// and again to this connection on each change. The desktop's alone (refused for the bridge).
    PhoneDevices,
    /// Optional: a new pairing (an earlier one ends `replaced`), Phone on. Answered by
    /// [`ServerMsg::PairOffer`] (to this connection only), or [`ServerMsg::PairRefused`]. It ends
    /// `cancelled` if this connection closes first.
    PairStart,
    /// Optional: Pair, on the PC, after [`ServerMsg::PairPending`], with the device's name.
    /// Answered by [`ServerMsg::PairEnded`] and a new `phone_devices`, or `pair_refused`.
    PairConfirm { offer_id: String, name: String },
    /// Optional: Cancel, on the PC. Answered by [`ServerMsg::PairEnded`] `cancelled`.
    PairCancel { offer_id: String },
    /// Optional: removes device `device_id`; a live connection of it is closed at once.
    /// Answered by `phone_devices`, or `pair_refused` `no_device`.
    PhoneRevoke { device_id: String },
    /// Optional: removes every device and makes new PC keys, so every QR and pairing made before is
    /// void. Answered by `phone_devices`.
    PhoneUnpairAll,
    // ---- The Tailscale transport (the same plan, Task 7; FEATURE_PHONE_SERVE; phone_serve.rs) ----
    /// Optional ([`crate::FEATURE_PHONE_SERVE`]): checks Tailscale Serve now, read-only (Customize →
    /// Phone opened, or its Check again; never on a timer). Answered by [`ServerMsg::PhoneServe`].
    /// The desktop's alone (refused for the bridge).
    PhoneServe,
    // ---- Web Push to the installed phone app (the same plan, Task 10; FEATURE_PHONE_PUSH; phone_push.rs) ----
    /// Optional ([`crate::FEATURE_PHONE_PUSH`]), from the bridge's role only (the bridge builds it
    /// with the channel's paired device): the PC's VAPID key, or this device's subscription kept or
    /// deleted. Answered by [`ServerMsg::PhonePush`].
    PhonePush(crate::phone_push::PhonePush),
    /// Optional ([`crate::FEATURE_PHONE_PUSH`]): Send test to device `device_id`'s subscription.
    /// Answered by `phone_devices` with its push's new status, or `pair_refused` (`no_device`,
    /// `no_push`). The desktop's alone (refused for the bridge).
    PhonePushTest { device_id: String },
    // ---- Per-agent models through approved subagent files ("Decided 2026-11-28"; FEATURE_AGENT_FILES) ----
    /// Optional ([`crate::FEATURE_AGENT_FILES`]): the project's agent files as Kaava wrote them,
    /// and its recorded writes. Answered by [`ServerMsg::AgentFiles`]. Reads only.
    AgentFiles { project: String },
    /// Optional: the exact files team `team` would have in the project's `.claude/agents/kaava/`
    /// (each file's full text and its diff), and the lead's effort as the project's `effortLevel`.
    /// `isolate`: each definition gets `isolation: worktree` (the protection check found a shared
    /// working tree). With `undo` (the id of the project's last write) instead of `team`, the
    /// change is that write's undoing: every file back to exactly its bytes from before, and the
    /// lead's `effortLevel` back to its value before that same Approve (the preview's `setting`),
    /// all or nothing. `effort_only` with `undo` (Stop using them): only that `effortLevel` back,
    /// the files left as they are. Nothing is written. Answered by [`ServerMsg::AgentFilesPreview`],
    /// or `agent_files_refused`.
    AgentFilesPreview {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<Box<crate::playbooks::TeamSpec>>,
        #[serde(default, skip_serializing_if = "is_false")]
        isolate: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        undo: Option<i64>,
        #[serde(default, skip_serializing_if = "is_false")]
        effort_only: bool,
        /// ([`crate::FEATURE_COS_WORKTREE`]) The team's lead tab, with `team`: when it works in its
        /// own worktree of this project, the same files are previewed for that worktree's
        /// `.claude/agents/kaava/` too (`mirror`), written on the same Approve, undone by the same Undo.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead: Option<SessionId>,
    },
    /// Optional: the user approved the preview `token` names, and `files` are the texts they were
    /// shown, every changed file's: written only if they are exactly the preview's and every file is
    /// still as it was read; then the preview's `effortLevel` change. Answered by `agent_files`, or
    /// `agent_files_refused`.
    /// `mirror_files` ([`crate::FEATURE_COS_WORKTREE`]): the texts shown for the preview's `mirror`.
    AgentFilesWrite {
        token: String,
        files: Vec<crate::agent_files::ApprovedFile>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        mirror_files: Vec<crate::agent_files::ApprovedFile>,
    },
    // ---- The Windows notification, shown by the supervisor ([`crate::FEATURE_OS_NOTIFY`]; os_notify.rs) ----
    /// Optional ([`crate::FEATURE_OS_NOTIFY`]): the switch and the Start-menu shortcut for the
    /// desktop whose bundle identifier is `identifier` (its toasts' AppUserModelID, kept by the
    /// supervisor for the toasts it shows while no desktop is connected). Answered by
    /// [`ServerMsg::OsNotify`]; an identifier that isn't Kaava's is an `error`.
    OsNotifyStatus { identifier: String },
    /// Optional ([`crate::FEATURE_OS_NOTIFY`]): makes (`create`) or removes the Start-menu shortcut
    /// for `identifier`, only on the user's click. Remove removes only a shortcut whose target and
    /// AppUserModelID are Kaava's. Answered by [`ServerMsg::OsNotify`], or an `error` with why.
    OsNotifyShortcut { identifier: String, create: bool },
    // ---- The Chief of Staff (docs/plans/2026-11-28-chief-of-staff-teams.md, §5; FEATURE_COS; cos.rs) ----
    /// Optional ([`crate::FEATURE_COS`]): project `project`'s Chief of Staff folder as it stands,
    /// once. Answered by [`ServerMsg::Cos`]. Reads only.
    CosFolder { project: String },
    /// Optional: the project's Chief of Staff settings (Kaava's, in `state.db`; nothing is written
    /// in the project): its folder (relative to the project, under it), and, when given, the
    /// leeway level and the heartbeat's minutes (absent: unchanged). Answered by `cos`.
    SetCosFolder {
        project: String,
        folder: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leeway: Option<crate::cos::Leeway>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heartbeat_min: Option<u32>,
    },
    /// Optional: [`ServerMsg::Cos`] at once, then on each change of the folder's files (at most 2 a
    /// second). `leads`: the leads' tabs the client knows, so a lead's report state follows its tab
    /// too. Sent again, it replaces `leads`. At most [`crate::cos::MAX_WATCHED_COS`] projects.
    WatchCos {
        project: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        leads: Vec<crate::cos::CosLeadTab>,
    },
    /// Optional: no more `cos` for `project` on this connection.
    UnwatchCos { project: String },
    /// Optional (the questions panel, §2.2): the newest `kaava-questions` block Claude wrote in
    /// session `session_id` at or after `after` (Unix ms), read-only from its transcript. Answered
    /// by [`ServerMsg::QuestionsReply`]. Types nothing.
    QuestionsReply { session_id: SessionId, after: u64 },
    /// Optional: offer `id` dismissed: Not now, or Never for this (`never`). Kept in `state.db`.
    /// Answered by `cos` to every watcher of the project.
    OfferDismiss {
        project: String,
        id: String,
        #[serde(default, skip_serializing_if = "is_false")]
        never: bool,
    },
    // ---- Smart mode (the Chief of Staff plan, Part S; FEATURE_SMART; cos.rs) ----
    /// Optional ([`crate::cos::FEATURE_SMART`]): the agents session `session_id`'s lead and its
    /// subagents started, as their transcripts say (each Agent call's asked `model` and `effort`,
    /// its result's model and tokens), read once on this request and never watched (the Spend
    /// view's drill-down; SM1). Answered by [`ServerMsg::SpawnFacts`]. Types nothing.
    SpawnFacts { session_id: SessionId },
    // ---- Agent teams, when the user runs them (the controller plan, M3.1; agent_teams.rs) ----
    /// Optional ([`crate::agent_teams::FEATURE_AGENT_TEAMS`]): this connection watches the live
    /// agent teams in Claude's folder, read-only; answered at once by [`ServerMsg::AgentTeams`] and
    /// again at each change. Nothing is watched while Claude's `teams` folder is missing (checked
    /// again at each `watch_agent_teams`). Types nothing.
    WatchAgentTeams,
    /// Optional: the connection no longer watches the agent teams; the last watcher gone, every
    /// watch stops.
    UnwatchAgentTeams,
    /// Optional ([`crate::FEATURE_SPY_BATCH`]): [`ClientMsg::WatchSpy`] (once per connection, with
    /// it), and the states the Spy publishes in one pass come as one [`ServerMsg::Spies`] (one
    /// state alone still comes as a [`ServerMsg::Spy`]).
    WatchSpyBatched,
    /// Optional, once after `welcome` (before its watches, or they are sent again): the features of
    /// `welcome` this client understands as a reader. Today only [`crate::FEATURE_COS_CHANGES`]
    /// counts: with it, `plan` and `plan_version` carry the `reopened` and `cancelled` states and
    /// the change-request fields (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.1).
    /// Without it (every client from before), they are sent as an older supervisor sent them:
    /// the two states `unknown` and the fields left out, since an older `checkPlan` refuses a whole
    /// plan with a state it doesn't know. Words the supervisor doesn't know are ignored. No reply.
    ClientFeatures { features: Vec<String> },
    // ---- Change requests and mockups (docs/plans/2026-11-29-change-requests-and-mockups.md, §5;
    // FEATURE_MOCKUPS; mockups.rs) ----
    /// Optional ([`crate::FEATURE_MOCKUPS`]): stage one attached file for project `project` in
    /// Kaava's inbox (its data folder, never the project): a dropped file's path, or a picked or
    /// pasted file's bytes; `name` is the file's own name, kept in memory only. Answered by
    /// [`ServerMsg::InboxStaged`].
    InboxStage { project: String, from: crate::mockups::InboxFrom, name: String },
    /// Optional: a staged file removed (the sheet's Remove). Answered by [`ServerMsg::InboxState`].
    InboxRemove { id: String },
    /// Optional: one mockup, shot, staged file or capture's bytes, read once for the compare overlay
    /// or the Look row (never watched): `path` as the `cos` message, an [`ServerMsg::InboxStaged`]
    /// or a [`ServerMsg::Captured`] named it (a capture as `capture:<id>`). Answered by
    /// [`ServerMsg::Image`].
    ImageRead { project: String, path: String },
    /// Optional: the user's "Allow for this project" for Capture of `origin`
    /// (`http://localhost:5173`); a row in `state.db`.
    CaptureAllow { project: String, origin: String },
    /// Optional: one capture of this PC's own page in a hidden headless Edge, `w` × `h`, with every
    /// outside host blocked; sealed in Kaava's data. Answered by [`ServerMsg::Captured`].
    Capture {
        project: String,
        target: crate::mockups::CaptureTarget,
        w: u32,
        h: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<String>,
    },
    /// Optional: Hand to the lead: capture `id`, unsealed into the inbox. Answered by
    /// [`ServerMsg::InboxStaged`].
    CaptureHand { id: String },
    // ---- ACP agents (docs/plans/2026-11-29-acp-adapter.md, §4; FEATURE_ACP; acp.rs) ----
    /// Optional ([`crate::FEATURE_ACP`]): the live ACP sessions and the ended ones kept in
    /// `state.db`, answered by [`ServerMsg::AcpSessions`]; from then on this connection is sent
    /// [`ServerMsg::AcpSession`] at each session's change.
    AcpSessions,
    /// Optional: start ACP agent `agent` (`acp:opencode`, or [`crate::acp::ACP_CUSTOM`] with
    /// `command`, an exe the user picked and literal arguments, named `label`) in folder `cwd`, with
    /// launch profile `profile`. Answered by [`ServerMsg::AcpSession`] (state `starting`) or
    /// [`ServerMsg::AcpRefused`]. Kaava sends the agent `initialize` (v1, no file system, no
    /// terminal) and `session/new` with no MCP servers, and picks no mode.
    AcpStart {
        agent: String,
        cwd: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<Box<crate::ShellCommand>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Optional: session `id`'s events from sequence number `from_seq` (0: all it still holds), then
    /// each new one, as [`ServerMsg::AcpEvents`] (coalesced per 100 ms while it streams).
    AcpWatch { id: SessionId, from_seq: u64 },
    /// Optional: no more events of session `id` to this connection.
    AcpUnwatch { id: SessionId },
    /// Optional: the user's text, sent as one `session/prompt` text block, or held while a turn runs
    /// (MC3). Answered by [`ServerMsg::AcpReceipt`] with `prompt_id` (the client's own id), again
    /// when a held one is sent.
    AcpPrompt { id: SessionId, prompt_id: String, text: String },
    /// Optional: the user's Stop: `session/cancel`, then `cancelled` for every open permission
    /// request. Nothing else is answered.
    AcpCancel { id: SessionId },
    /// Optional: the user closed the tab (the client asked first if a request was open): as
    /// [`ClientMsg::AcpCancel`], then `session/close` if advertised, and the agent stopped.
    AcpClose { id: SessionId },
    /// Optional: the user's click on mode `mode_id` in the tab's mode menu; a mode that asks less
    /// needs `confirmed` (the sheet seen). Kaava never sets a mode by itself.
    AcpSetMode {
        id: SessionId,
        mode_id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        confirmed: bool,
    },
    /// Optional: the user's click on an agent-handled sign-in method; then `session/new` again.
    AcpAuthenticate { id: SessionId, method_id: String },
    /// Optional: the user's click on option `option_id` of permission request `request_id`: the
    /// only `selected` answer Kaava ever sends. Answered by [`ServerMsg::AcpAnswered`] or
    /// [`ServerMsg::AcpAnswerRefused`].
    AcpAnswer { id: SessionId, request_id: String, option_id: String },
    /// Optional: resume ended session `row` (from `state.db`) by its id: `session/load` if its agent
    /// advertises it, else `session/resume`, else refused. Never the most recent one by itself.
    AcpResume { row: i64 },
    /// Optional: Choose conversation…: agent `agent`'s conversations for folder `cwd`
    /// (`session/list`, when advertised), answered by [`ServerMsg::AcpConversations`].
    AcpList { agent: String, cwd: String },
    // ---- New project (docs/plans/2026-11-29-new-project.md; FEATURE_PROJECT_CREATE; new_project.rs) ----
    /// Optional ([`crate::FEATURE_PROJECT_CREATE`]): on the user's click, make folder `name` in
    /// `parent` (it must not exist), with `init_git` run exactly `git init` in it (the one mutating
    /// git call Kaava makes, decided 2026-11-29: only in a folder it just made), copy `files` into
    /// it (plans under `docs/plans/`, mockups in the Chief of Staff's `docs/cos/mockups/`), and add
    /// it as a project. Nothing is committed. Answered by [`ServerMsg::ProjectCreated`] or
    /// [`ServerMsg::ProjectCreateRefused`]. Never from the phone.
    ProjectCreate {
        parent: String,
        name: String,
        init_git: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<crate::new_project::NewFile>,
    },
    // ---- Run plan… (the walkthrough; FEATURE_PLAN_FIND; plan_find.rs) ----
    /// Optional ([`crate::FEATURE_PLAN_FIND`]): the plan files project folder `path` (absolute)
    /// holds and its shape, read-only and capped. Answered by [`ServerMsg::PlanFound`]. Never from
    /// the phone.
    PlanFind { path: String },
    /// Optional ([`FEATURE_SPAWN_REQ`]; found 2026-12-15): `msg`, a spawn (`spawn`, `spawn_agent`,
    /// `spawn_isolated`, `resume_in`, `reopen`), handled exactly as if sent alone, but its answer
    /// (`spawned`, `error` or `resume_refused`) comes as [`ServerMsg::Answer`] with the same `req`,
    /// so the client gives it to the tab that asked, whatever the order. `req` is the client's own
    /// number. Any other `msg` is handled as sent alone, its answers not wrapped; a request inside
    /// a request is refused.
    ///
    /// `key` ([`FEATURE_SPAWN_KEY`]): the client's own id of this one start, new for each and the same
    /// when it is asked again on a new connection because its answer was lost. A key already known
    /// starts nothing: it is answered as the first was, once that is done (a failure too: to try
    /// again, a new key).
    ///
    /// Since [`FEATURE_SPAWN_KEY`], `resume_agent` in a request is answered so as well (`resumed`,
    /// `error` or `resume_refused`).
    Request {
        req: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        msg: Box<ClientMsg>,
    },
    /// Kaava Remote ([`crate::FEATURE_PHONE_REMOTE`]): the phone types into a tab ([`crate::remote`]).
    /// Answered [`ServerMsg::RemoteInputOk`] or [`ServerMsg::RemoteInputRefused`].
    RemoteInput(crate::RemoteInput),
    /// ([`crate::FEATURE_PHONE_REMOTE`]) Shows session `session_id` with up to `lines` of history
    /// ([`crate::MAX_VIEW_LINES`] at most), in place of this connection's last view:
    /// [`ServerMsg::View`] now and as it changes, or [`ServerMsg::ViewRefused`].
    ViewOpen { session_id: SessionId, lines: u16 },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The phone has drawn view `seq`: the next may come.
    ViewAck { session_id: SessionId, seq: u64 },
    /// ([`crate::FEATURE_PHONE_SCROLL`]) The phone scrolls the program in session `session_id`, one
    /// that scrolls itself (a full screen one), by `lines` (less than 0: back), as the PC's mouse
    /// wheel does. No answer: the view shows it. Nothing while the tab is asking.
    ViewScroll { session_id: SessionId, lines: i16 },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) No more views of `session_id`.
    ViewClose { session_id: SessionId },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The phone fits session `session_id` to its screen:
    /// [`ServerMsg::Sized`], or [`ServerMsg::SizeRefused`] (a tab that is asking keeps its size).
    SizeTake { session_id: SessionId, cols: u16, rows: u16 },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The size is the PC's again: from the phone, or from the PC when
    /// its user types, clicks or scrolls in the tab.
    SizeRelease { session_id: SessionId },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) How long nobody has used the PC: [`ServerMsg::PcUse`].
    PcUse,
    /// ([`crate::FEATURE_PHONE_REMOTE`]) From the desktop: its projects and its tabs' names now, all of
    /// them, at the start and whenever they change. It also makes this connection one that is told
    /// of tabs a phone starts and closes.
    Workspace(crate::RemoteWorkspace),
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The desktop's [`ServerMsg::Workspace`] and each tab's
    /// [`ServerMsg::TabState`], now and on change.
    WatchWorkspace,
    /// ([`crate::FEATURE_PHONE_REMOTE`]) An agent tab's last finished answer: [`ServerMsg::LastAnswer`].
    /// To the desktop with Kaava Remote off too ([`crate::FEATURE_ANSWER_DESK`]).
    LastAnswer { session_id: SessionId },
    /// ([`crate::FEATURE_PHONE_TALK`]) An agent tab's conversation: what came after byte `from` of
    /// conversation `conv`, or its last `most` items: [`ServerMsg::Talk`].
    Talk {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        conv: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u64>,
        most: u32,
    },
    /// ([`crate::FEATURE_PHONE_STEPS`]) What tool call `step` of conversation `conv` printed and
    /// changed: [`ServerMsg::TalkStep`].
    TalkStep { session_id: SessionId, conv: String, step: String },
    /// ([`crate::FEATURE_SENT_RUNS`]) What run `run`, sent out by session `session_id`'s agent, did:
    /// [`ServerMsg::SentTalk`], whole; nothing new since byte `from`: no items.
    SentTalk {
        session_id: SessionId,
        run: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<u64>,
    },
    /// ([`crate::FEATURE_PHONE_SHELLS`]) Shell `session_id`'s commands that changed after `after`, of
    /// the run `run`; without it, its last `most`: [`ServerMsg::ShellCommands`].
    ShellCommands {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<String>,
        #[serde(default)]
        after: u64,
        most: u32,
    },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) A new tab in project `project` (its id), as wide as the phone:
    /// [`ServerMsg::RemoteStarted`] or [`ServerMsg::RemoteStartRefused`] with the same `id`.
    RemoteStart { id: String, project: String, kind: crate::RemoteKind, cols: u16, rows: u16 },
    /// ([`crate::FEATURE_PHONE_TASKS`]) From a phone: what task `task` of the desktop's list
    /// ([`crate::RemoteTask::id`]) changed, read now, with the diff: [`ServerMsg::TaskSeen`].
    TaskSee { task: u64 },
    /// ([`crate::FEATURE_PHONE_TASKS`]) From a phone: a task `text` for `agent`, given from tab
    /// `session_id`, whose [`crate::RemoteTab::gives`] names that agent. The desktop's window opens
    /// it, as from its own dialog. [`ServerMsg::TaskGiven`] with the same `id`. An `id` asked again
    /// within a minute gives nothing more.
    TaskGive { id: String, session_id: SessionId, agent: String, text: String },
    /// ([`crate::FEATURE_PHONE_TASKS`]) The desktop's answer to [`ServerMsg::TaskAsked`]: the task it
    /// opened, or none.
    TaskTaken {
        ask: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<u64>,
    },
    /// ([`crate::FEATURE_PHONE_DUO`]) From a phone: tab `session_id` builds `text` and the other critiques
    /// it, or the two discuss it. `with`: the other tab, when the phone shows the two together; without
    /// it, the tab's partner on the PC, or one opened for it. [`ServerMsg::DuoStarted`] with the same
    /// `id`; an `id` asked again within [`crate::DUO_KEPT`] begins nothing more.
    DuoStart {
        id: String,
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        with: Option<SessionId>,
        kind: crate::DuoKind,
        text: String,
    },
    /// ([`crate::FEATURE_PHONE_DUO`]) The desktop's answer to [`ServerMsg::DuoAsked`]: it has begun, or
    /// `why` not, as a sentence.
    DuoTaken {
        ask: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// ([`crate::FEATURE_PHONE_DUO`]) From a phone: Stop, for the one whose [`crate::RemoteDuo::run`] this is.
    DuoStop { run: u64 },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) Ends session `session_id` if it runs, and removes it:
    /// [`ServerMsg::RemoteClosed`].
    RemoteClose { session_id: SessionId },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) From the bridge itself, first: the paired device this
    /// connection is, as its channel proved it. Answered [`ServerMsg::RemoteUnlocked`] or
    /// [`ServerMsg::RemoteLocked`].
    RemoteDevice { device: crate::PhoneDevice },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The PIN, on a locked phone.
    RemoteUnlock { pin: String },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) Sets the PIN ([`crate::PIN_DIGITS`] digits), or removes it: from an
    /// unlocked phone, or the desktop (which also lets every locked-out phone in again). A phone must
    /// say the PIN there is as `old`; a wrong one counts as a wrong try. Answered once it is saved:
    /// [`ServerMsg::RemoteUnlocked`], or [`ServerMsg::RemotePinRefused`].
    RemotePin {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pin: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old: Option<String>,
    },
    /// ([`crate::FEATURE_PHONE_PHOTOS`]) A picture for a message to come: a JPEG, base64, at most
    /// [`crate::MAX_PHOTO_BYTES`]. Answered [`ServerMsg::PhotoKept`] by its `id`.
    PhotoPut { id: String, data: String },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) What phones did here: [`ServerMsg::RemoteLog`]. The desktop's
    /// alone; `clear`: forgotten first.
    RemoteLog {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        clear: bool,
    },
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
/// placement in its state database across runs, and understands [`ClientMsg::LoadState`],
/// [`ClientMsg::SaveWindow`], [`ClientMsg::SaveLayout`] and [`ClientMsg::SetSetting`]. Listed only
/// while its state database is open. `SessionInfo::key` is sent either way.
pub const FEATURE_PERSIST: &str = "persist";

/// In [`ServerMsg::Welcome`]'s `features`: the supervisor links Claude tabs to their
/// conversations, read-only, from Claude's own pid files, and understands [`ClientMsg::WatchLinks`].
pub const FEATURE_AGENT_LINK: &str = "agent_link";

/// In [`ServerMsg::Welcome`]'s `features`: the supervisor starts isolated sessions with Claude
/// Code's own worktrees ([`ClientMsg::SpawnIsolated`], [`ClientMsg::IgnoreWorktrees`],
/// [`ServerMsg::WorktreeIgnore`], [`SessionInfo::worktree`]).
pub const FEATURE_WORKTREE: &str = "worktree";

/// In [`ServerMsg::Welcome`]'s `features` (M8): the supervisor understands the hook feed's
/// messages ([`ClientMsg::WatchHooks`] and the rest, `crate::hooks`), whether its intake is on
/// (the `agent_hooks` setting) or off.
pub const FEATURE_HOOKS: &str = "hooks";

/// Why what a client saves can't be written ([`ServerMsg::Saving`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveTrouble {
    DiskFull,
    ReadOnly,
    /// The disk or the file reported an error; or a value this build doesn't know.
    #[serde(other)]
    Failed,
}

/// In [`ServerMsg::Welcome`]'s `features` (found 2026-12-15): the supervisor understands
/// [`ClientMsg::Request`] and answers it with [`ServerMsg::Answer`].
pub const FEATURE_SPAWN_REQ: &str = "spawn_req";

/// In [`ServerMsg::Welcome`]'s `features`: a [`ClientMsg::Request`]'s `key` is understood.
pub const FEATURE_SPAWN_KEY: &str = "spawn_key";
/// The longest `key`; ASCII letters, digits and `-` only.
pub const MAX_SPAWN_KEY: usize = 64;

/// In [`ServerMsg::Welcome`]'s `features`: [`ServerMsg::LinksTold`] ends the links' first telling.
pub const FEATURE_LINKS_TOLD: &str = "links_told";

/// Why a PIN was not set or removed ([`ServerMsg::RemotePinRefused`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinRefusal {
    /// `old` is not the PIN there is, or was not said.
    Wrong,
    /// The new one is not [`crate::PIN_DIGITS`] digits.
    Bad,
    /// It could not be saved; or a value this build doesn't know.
    #[serde(other)]
    NotSaved,
}

/// A Claude Code hook event, as the supervisor's hook intake passes it on (M8 spike): names and
/// ids only. No tool input, prompt, message or report text crosses here: what the event carried
/// beyond these stays in the intake's memory for the moment it is read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HookSignal {
    /// `hook_event_name`: `SubagentStart`, `SubagentStop`, `Notification`, `PermissionRequest`,
    /// `SessionStart`, `SessionEnd`, `Stop`, ...
    pub event: String,
    /// Claude Code's own `session_id` (the conversation), when the event carried one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_type: Option<String>,
    /// `Notification`'s `notification_type` (`permission_prompt`, `idle_prompt`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification_type: Option<String>,
    /// The tool's name (`PermissionRequest`, `PreToolUse`, `PostToolUse`): never its input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
}

/// The longest layout [`ClientMsg::SaveLayout`] may carry, as JSON text.
pub const MAX_LAYOUT_BYTES: usize = 64 * 1024;

/// OSC 9;4 progress (ConEmu's, which Windows Terminal shows on the taskbar): `state` 0 none, 1
/// normal, 2 error, 3 indeterminate, 4 paused; `value` 0-100.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub state: u8,
    pub value: u8,
}

/// An agent CLI's own report of its state (OSC 7501, Codex CLI 0.179 and later:
/// `ESC ] 7501 ; state=<state>:app=<app>[:kind=<kind>][:id=<id>] BEL`). `state` as sent:
/// `working`, `blocked` (it waits for the user: `kind` says why, `permission` for an approval),
/// `done` (a turn ended) or `idle` (at its prompt); `state=clear` (it left, or a block ended) is no
/// report at all. Each value is ASCII, at most 32 bytes; a report without `app` is ignored.
///
/// `kind` [`AGENT_SEEN`]: not the program's own word. It said nothing of itself (Grok does so only where
/// its settings or the terminal ask for it); Kaava found its process in the shell, and `state` is what its
/// title says, or `unknown`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentReport {
    pub app: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

/// An [`AgentReport`]'s `kind` for an agent Kaava found by its process, not by its own report.
pub const AGENT_SEEN: &str = "seen";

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
    Exited {
        session_id: SessionId,
        exit_code: Option<u32>,
        /// Kaava ended it (a Kill or a close from any client, or the supervisor's stop), as the
        /// trigger feed knows: its exit is no failure, whatever its code. A client that didn't
        /// ask for the kill (the phone) shows it Ended, as the PC does. Sent only when true.
        #[serde(default, skip_serializing_if = "is_false")]
        killed: bool,
    },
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
    /// `agent`: the last [`AgentReport`] its program sent (OSC 7501), absent if none or cleared.
    Signals {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default)]
        cursor_hidden: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<Progress>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<AgentReport>,
        #[serde(default, skip_serializing_if = "is_false")]
        bell: bool,
    },
    /// The reply to [`ClientMsg::Flush`]: every screen that changed is written.
    Flushed,
    /// The reply to [`ClientMsg::ClearSaved`]: done.
    Cleared {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<SessionId>,
    },
    /// The reply to [`ClientMsg::ResumeCheck`]: it may be resumed, in `folder` (`start_folder`: the
    /// tab's own, so no confirmation is asked).
    ResumeReady { session_id: SessionId, folder: String, start_folder: bool },
    /// The reply to [`ClientMsg::ResumeCheck`] or [`ClientMsg::ResumeAgent`]: not resumed, and why.
    ResumeRefused {
        session_id: SessionId,
        reason: ResumeRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        live_session: Option<SessionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
    },
    /// The reply to [`ClientMsg::Brief`] (boxed: the largest message by far).
    Brief { session_id: SessionId, brief: Box<Brief> },
    /// The reply to [`ClientMsg::ResumeAgent`]: the fresh tab, resumed from session `from`.
    Resumed { from: SessionId, session: SessionInfo },
    /// After [`ClientMsg::WatchLinks`]: a Claude tab's link changed (or, at once, is this).
    Link { session_id: SessionId, link: AgentLink },
    // ---- The Spy (the Spy plan, Task 4) ----
    /// After [`ClientMsg::WatchSpy`]: what session `session_id`'s agents are doing (its lead's tool
    /// call, its children), all that is known (boxed: one of the larger messages).
    Spy { session_id: SessionId, spy: Box<crate::SpyState> },
    /// The reply to [`ClientMsg::SpyDetail`]: the child's last 8 tool calls, oldest first (none if
    /// the child is not known).
    SpyDetail { session_id: SessionId, child: String, tools: Vec<crate::ToolNow> },
    /// After [`ClientMsg::WatchSpyBatched`]: two or more sessions' [`ServerMsg::Spy`] states,
    /// published in one pass, in one message (each as its own `spy` would be).
    Spies { spies: Vec<crate::SpyOf> },
    /// After the `spawned` of a [`ClientMsg::SpawnIsolated`]: the repository at `path` does not
    /// ignore Claude Code's worktrees (`.claude/worktrees/`), and the user was not asked about it
    /// yet. Ask once; the answer is [`ClientMsg::IgnoreWorktrees`].
    WorktreeIgnore { path: String },
    /// After the `spawned` of a [`ClientMsg::SpawnTask`]: the copy session `session_id` works in.
    TaskStarted { session_id: SessionId, task: crate::TaskCopy },
    /// The reply to [`ClientMsg::TaskLook`]: `changes`, or `why` there are none to give (`gone`: the
    /// folder is no longer there, or is no task's copy).
    TaskLooked {
        copy: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changes: Option<Box<crate::TaskChanges>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        gone: bool,
    },
    /// After every [`ServerMsg::TaskLooked`] with its changes (until it comes, nothing is known): the files git
    /// ignores that were made in the copy, which are not brought in and go with it (`files`: some, a
    /// folder's name for all in it, `/` at its end; `more`: how many beyond). Not what builds make. First of them an
    /// agent's own worktrees (`.claude/worktrees/…`), ignored or not: with one, a removal is `unbrought`.
    TaskIgnored {
        copy: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: u32,
        /// Git could not say, or not soon: there may be such files that are not named here.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unknown: bool,
    },
    /// The reply to [`ClientMsg::Work`]: `work`, or `why` the changes can't be told; and `tests`, the last
    /// test run this session's conversation shows, `None` when it shows none.
    Work {
        session_id: SessionId,
        /// As asked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        since: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<Box<crate::Work>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tests: Option<Box<crate::Check>>,
    },
    /// The reply to [`ClientMsg::TaskBring`].
    TaskBrought { copy: String, brought: crate::TaskBrought },
    /// The reply to [`ClientMsg::TaskRemove`]: `why`: it is still there; `unbrought`: because it holds
    /// changes not brought in.
    TaskRemoved {
        copy: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        unbrought: bool,
    },
    /// To a `native` client that loaded or saved its state (found 2026-12-28): what it saves can't be
    /// written now, and why; absent: it can again. Said when that changes, and at once if it is so.
    Saving {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trouble: Option<SaveTrouble>,
    },
    /// The reply to [`ClientMsg::LoadState`]: the client's saved window (absent if none), its tabs
    /// in order (each names a session in the `sessions` list this connection now gets), its layout
    /// (absent if none), the restore mode and retention period, and its other saved settings.
    /// Other replies may arrive before it.
    State {
        restore_mode: RestoreMode,
        retention_days: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<WindowPlacement>,
        #[serde(default)]
        tabs: Vec<TabRecord>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layout: Option<serde_json::Value>,
        #[serde(default)]
        settings: BTreeMap<String, String>,
    },

    // ---- Repo watching ([`crate::FEATURE_REPO`]; crates/kaava-ipc/src/repo.rs) ----
    /// After [`ClientMsg::WatchRepo`] of `path` (spelled as the client sent it): where its
    /// repository stands, at once and on each change; `null` when `path` is in no repository (or
    /// git is not installed).
    Repo { path: String, repo: Option<Box<crate::RepoState>> },

    // ---- The review ([`crate::FEATURE_REVIEW`]; crates/kaava-ipc/src/review.rs) ----
    /// After [`ClientMsg::ReviewOpen`]: session `session_id`'s review.
    Review { session_id: SessionId, review: Box<crate::review::Review> },
    /// The reply to [`ClientMsg::ReviewApprove`]: the checkpoint was written at `at`.
    Reviewed { session_id: SessionId, at: u64 },
    /// The reply to a [`ClientMsg::ReviewApprove`] with `seen_to` that was not taken: nothing was
    /// written (the phone companion plan, §4.1).
    ReviewRefused { session_id: SessionId, reason: crate::bridge::ReviewRefusal },
    /// After [`ClientMsg::WatchReviews`]: where agent session `session_id`'s review stands.
    /// `reviewed_at`: its last Approve (absent: never approved). `unreviewed_since`: present when
    /// there is work no Approve covers, from when (the first record after the last Approve, or the
    /// conversation's start); absent when everything seen is reviewed, or nothing is known.
    ReviewMark {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reviewed_at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unreviewed_since: Option<u64>,
    },
    // ---- The collision radar ([`crate::FEATURE_COLLISIONS`]; crates/kaava-ipc/src/radar.rs) ----
    /// After [`ClientMsg::WatchCollisions`]: a collision, new or changed (all that is known of it).
    /// `sessions`: the sides, lowest id first (one for `within_lead` and `edited_outside`);
    /// `worktree`: the folder's worktree root ("" outside every repository); `other_worktree`: the
    /// second worktree of a `merge_overlap`; `files`: the latest edited first, 20 at most, `more`
    /// counting the rest; `since`: when it began (Unix ms); `dirty`: the repo watcher's last status
    /// lists every file as changed. Kaava can't tell whether the edits conflict.
    Collision {
        id: String,
        level: crate::CollisionLevel,
        sessions: Vec<SessionId>,
        worktree: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        other_worktree: Option<String>,
        files: Vec<crate::CollisionFile>,
        more: u32,
        since: u64,
        dirty: bool,
    },
    /// After [`ClientMsg::WatchCollisions`]: collision `id` is gone, and why.
    CollisionCleared { id: String, reason: crate::ClearReason },
    /// The reply to [`ClientMsg::TouchedFiles`]: the latest edited first (none for a session the
    /// radar knows nothing of).
    TouchedFiles { session_id: SessionId, files: Vec<crate::TouchedFile> },
    // ---- Peek ([`crate::FEATURE_PEEK`]; crates/kaava-ipc/src/peek.rs; the Spy plan, Task 6) ----
    /// After [`ClientMsg::PeekStart`]: session `session_id`'s visible screen now (boxed: one of the
    /// larger messages). A newer one replaces an older one still queued toward the client.
    Peek { session_id: SessionId, screen: Box<crate::PeekScreen> },
    // ---- The composer (the controller plan, M1.1; [`crate::FEATURE_COMPOSE`]; compose.rs) ----
    /// Where message `id`'s copy for `session_id` stands (after [`ClientMsg::Compose`],
    /// [`ClientMsg::CancelHeld`] or [`ClientMsg::SendHeld`], and as a held copy moves on). `reason`:
    /// why it is held or skipped (absent otherwise).
    Receipt {
        id: String,
        session_id: SessionId,
        state: crate::ReceiptState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<crate::ReceiptReason>,
    },
    // ---- The timeline (the review cards plan, §4; [`crate::FEATURE_TIMELINE`]; timeline.rs) ----
    /// After [`ClientMsg::TimelineOpen`]: session `session_id`'s events, oldest first, at most
    /// [`crate::MAX_TIMELINE_EVENTS`] (the newest), `earlier` counting those left out.
    Timeline {
        session_id: SessionId,
        events: Vec<crate::TimelineEvent>,
        #[serde(default, skip_serializing_if = "is_zero")]
        earlier: u32,
    },
    /// While a timeline is open: an event stored since.
    TimelineEvent { session_id: SessionId, event: crate::TimelineEvent },
    /// The reply to [`ClientMsg::TimelineAt`]: the frame and the git point asked for, each absent
    /// when it was not asked for or is gone (expired, cleared, unreadable).
    TimelineAt {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frame: Option<crate::TimelineFrame>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        git: Option<crate::TimelineGit>,
    },
    // ---- The quota forecaster ([`crate::FEATURE_USAGE`]; crates/kaava-ipc/src/usage.rs) ----
    /// After [`ClientMsg::WatchUsage`]: Claude Code's usage on this PC and its limits (boxed: one of
    /// the larger messages).
    Usage { usage: Box<crate::UsageState> },
    /// The reply to [`ClientMsg::StatuslineSnippet`].
    StatuslineSnippet { snippet: Box<crate::StatuslineSnippet> },
    // ---- The Build Map's plan (the controller plan, M1.5; [`crate::FEATURE_PLAN`]; plan.rs) ----
    /// After [`ClientMsg::WatchPlan`], and at each change: folder `path`'s plan. `file`: the plan
    /// file found (none: no plan file). `plan`: the last good plan (kept while `error` says why the
    /// file can't be read now; none before one ever read whole), seen at `seen_at` (Unix ms).
    /// `versions`: the times of the versions kept, oldest first. `commits`: per task, the recent
    /// commits whose subject names its id.
    Plan {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<Box<crate::plan::BuildPlan>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<crate::plan::PlanError>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen_at: Option<u64>,
        versions: Vec<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        commits: Vec<crate::plan::TaskCommits>,
        /// What the plan is read from ([`crate::plan::FEATURE_PLAN_SOURCE`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<crate::plan::PlanSource>,
        /// Since when each task's state has been what it is ([`crate::plan::FEATURE_PLAN_FILES`]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        changed: Vec<crate::plan::TaskSince>,
        /// The graph's frontier ([`crate::FEATURE_COS`]; the Chief of Staff plan, §5), computed by
        /// the supervisor so every client agrees. Absent from an older supervisor, and for a plan
        /// with no tasks.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frontier: Option<Box<crate::plan::PlanFrontier>>,
    },
    /// The reply to [`ClientMsg::PlanVersion`]: that version, opened (none: not kept, or not
    /// readable any more). `rev`: as asked.
    PlanVersion {
        path: String,
        at: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<Box<crate::plan::BuildPlan>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rev: Option<String>,
    },
    // ---- The Build Map's timeline and evidence (the controller plan, M2.6 and M2.7; plan.rs) ----
    /// The reply to [`ClientMsg::PlanHistory`]: the versions, oldest first. `skipped`: git versions
    /// that could not be read or parsed whole (said, never guessed); `more`: the history went on
    /// past [`crate::plan::HISTORY_GIT_MAX`] commits.
    PlanHistory {
        path: String,
        versions: Vec<crate::plan::HistoryVersion>,
        #[serde(default, skip_serializing_if = "is_zero")]
        skipped: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// The reply to [`ClientMsg::PlanTaskFiles`]: the files, most lines changed first (at most
    /// [`crate::plan::TASK_FILES_MAX`], `more` past that), over `commits` commits; `unread`: commits
    /// whose files could not be read.
    PlanTaskFiles {
        path: String,
        task: String,
        files: Vec<crate::plan::TaskFile>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: u32,
        commits: u32,
        #[serde(default, skip_serializing_if = "is_zero")]
        unread: u32,
    },
    /// The reply to [`ClientMsg::PlanSurvey`]: the planning files found (`docs/BUILD-PLAN.md`,
    /// `ROADMAP.md`, `docs/ROADMAP.md`, `TODO.md`, `PLAN.md`, `docs/plans/*.md` (the newest
    /// [`crate::plan::SURVEY_PLANS_MAX`], `more` past that), `CHANGELOG.md`, and `README.md` when
    /// it has an obvious roadmap section), names and sizes only. `history`: the folder's repository
    /// has a commit. `existing`: it has history, a planning file, or files beyond a new project's
    /// skeleton. `kaava_plans`: a `docs/plans/*.md` file reads as Kaava's own plan format (task
    /// headings with an As built note: [`crate::plan::PlanSource::KaavaPlans`] would show it).
    PlanSurvey {
        path: String,
        existing: bool,
        history: bool,
        files: Vec<crate::plan::SurveyFile>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        kaava_plans: bool,
        /// The Chief of Staff's skills found ([`crate::FEATURE_COS`]; its plan, §2.9): the names of
        /// `grilling`, `to-spec`, `to-tickets`, `implement-spec`, `code-review` and `tdd` that the
        /// project's `.claude/skills/` or the user's have (a folder with a `SKILL.md`), names only.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skills: Vec<String>,
    },
    // ---- The radar's actions (docs/plans/2026-11-27-collision-radar.md, Task 6; actions.rs) ----
    /// The reply to [`ClientMsg::Interrupt`]: Esc was written into session `session_id`.
    Interrupted { session_id: SessionId },
    /// The reply to [`ClientMsg::Interrupt`]: nothing was written, and why (`not_working` for an
    /// Idle tab, `needs_you`, `settling`, `not_claude`…).
    InterruptRefused { session_id: SessionId, reason: crate::ReceiptReason },
    // ---- The radar's Isolate (docs/plans/2026-11-27-collision-radar.md, Task 7; actions.rs) ----
    /// The reply to [`ClientMsg::IsolateCheck`]: how session `session_id` would be isolated.
    /// `name` and `branch`: Claude Code's worktree and branch; `base`: the commit it starts from
    /// (absent if git can't say); `folder`: the worktree's folder; `shared`: where the session works
    /// now; `files`: its uncommitted edits there; `prompt`: the new session's first message,
    /// editable. `plan_id` names it for [`ClientMsg::Isolate`].
    IsolatePlan {
        session_id: SessionId,
        plan_id: String,
        rung: crate::IsolateRung,
        name: String,
        branch: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        folder: String,
        shared: String,
        files: Vec<crate::IsolateFile>,
        prompt: String,
    },
    /// The reply to [`ClientMsg::IsolateCheck`] or [`ClientMsg::Isolate`]: not isolated, and why
    /// (`detail`: the checks' own words, when they have some). Nothing was started or typed.
    IsolateRefused {
        session_id: SessionId,
        reason: crate::IsolateRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// After [`ClientMsg::Isolate`]: the evidence is in. Session `session_id`'s work goes on in
    /// `new_session_id`, whose link names a folder inside its worktree `worktree`, on `branch`.
    Isolated { session_id: SessionId, new_session_id: SessionId, worktree: String, branch: String },
    /// After [`ClientMsg::Isolate`]: not confirmed yet, and why (sent when the reason changes).
    IsolatePending {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_session_id: Option<SessionId>,
        reason: crate::IsolatePending,
    },
    // ---- The timelines' switches (the review cards plan, RV10; [`crate::FEATURE_TIMELINE`]) ----
    /// The reply to [`ClientMsg::TimelineKeeps`] and [`ClientMsg::SetTimelineKeeps`]: folder
    /// `path` (as the client sent it) keeps timelines for its agent tabs (`agents`; on unless it
    /// was turned off) and its shell tabs (`shells`; off unless it was turned on); every timeline's
    /// frames and git points take `bytes` (sealed, as stored) and are kept `days` after each was
    /// taken.
    TimelineKeeps { path: String, agents: bool, shells: bool, bytes: u64, days: u32 },
    // ---- Project binders (docs/plans/2026-11-27-project-binders.md, §4; [`crate::FEATURE_BINDERS`]; binders.rs) ----
    /// After [`ClientMsg::WatchBinders`], and on each change: every binder (at most 64), the open
    /// ones by their place, then the closed ones, last opened first.
    Binders { binders: Vec<crate::BinderInfo> },
    /// After [`ClientMsg::WatchBinders`]: each session's binder. The first one lists every
    /// session; later ones only the entries that changed.
    Membership { entries: Vec<crate::MembershipEntry> },
    /// The reply to [`ClientMsg::SaveBinder`]: binder `id` was made or changed.
    BinderSaved { id: String },
    /// The reply to a binder message that changed nothing, and why. `path`: the folder it is
    /// about; `by`: the binder that has it (`taken`).
    BinderRefused {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        reason: crate::BinderRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
    },
    /// The reply to [`ClientMsg::SetBinderOpen`] `open: true`: binder `id`'s tabs (this client's,
    /// in order) and its sessions that can be restored, as [`ServerMsg::State`] and
    /// [`ServerMsg::Sessions`] give them for a launch, scoped to that binder.
    BinderState { id: String, tabs: Vec<TabRecord>, sessions: Vec<SessionInfo> },
    /// The reply to [`ClientMsg::SetBinderOpen`] `open: false`: closed, its screens saved.
    BinderClosed { id: String },
    /// The reply to [`ClientMsg::ForgetBinder`].
    BinderForgotten { id: String },
    /// After [`ClientMsg::WatchWorktrees`], and on each change: the worktrees of binder
    /// `binder_id`'s repositories, one entry per root that is a main checkout.
    Worktrees { binder_id: String, repos: Vec<crate::WorktreeRepo> },
    // ---- Launch profiles and the key store (FEATURE_PROFILES) ----
    /// Every profile (with `used_by` and `overridden`), each project's default, and every key's
    /// info (never a value).
    Profiles { profiles: Vec<crate::Profile>, project_defaults: Vec<crate::ProjectProfile>, secrets: Vec<crate::SecretInfo> },
    /// The reply to [`ClientMsg::ProfileSave`]: saved as `id`.
    ProfileSaved { id: String },
    /// A profile, a key or a profile folder was not saved, and why (`message` names variables,
    /// never a value).
    ProfileRefused { reason: crate::ProfileRefusal, message: String },
    /// The reply to [`ClientMsg::SecretSet`]: its info. **No message carries a key's value.**
    SecretSaved { secret: crate::SecretInfo },
    /// The reply to [`ClientMsg::ProfileTemplates`].
    ProfileTemplates { templates: Vec<crate::profiles::ProfileTemplate> },
    /// The reply to [`ClientMsg::ProfileFolder`]: the folder made, now the profile's.
    ProfileFolderMade { profile_id: String, path: String },
    /// The reply to [`ClientMsg::ShellSuggestions`] ([`crate::FEATURE_SHELL_COMMAND`]).
    ShellSuggestions { list: Vec<crate::ShellSuggestion> },
    // ---- A project's model and effort (FEATURE_PROJECT_MODEL) ----
    /// Every project's model and effort (and the one asked for), the models the picker offers,
    /// the efforts, and every change Kaava made to a project's Claude settings.
    ProjectModels { list: Vec<crate::project_model::ProjectModel>, models: Vec<crate::project_model::ModelChoice>, efforts: Vec<String>, writes: Vec<crate::project_model::SettingWrite> },
    /// Why a project's model, effort or settings change was not made (`message` in words).
    ProjectModelRefused { reason: crate::project_model::ProjectModelRefusal, message: String },
    /// The reply to [`ClientMsg::ClaudeSettingPreview`]: the change, for the user to approve.
    ClaudeSettingPreview { preview: crate::project_model::SettingPreview },
    /// The reply to [`ClientMsg::ClaudeSettingWrite`]: written, and recorded.
    ClaudeSettingWritten { write: crate::project_model::SettingWrite },
    // ---- Agent CLIs (FEATURE_AGENTS) ----
    /// The reply to [`ClientMsg::Agents`]: every adapter, in the order they are asked.
    Agents { list: Vec<crate::AgentInfo> },
    // ---- Push channels and the trigger feed (FEATURE_TRIGGERS, FEATURE_PUSH) ----
    /// After [`ClientMsg::WatchTriggers`]: tab `session_id`'s trigger, at `at` (Unix ms).
    Trigger { session_id: SessionId, kind: crate::push::TriggerKind, at: u64 },
    /// Both channels as they stand (never a key, never a webhook's URL).
    PushChannels { channels: Vec<crate::push::PushChannel> },
    /// A push message changed nothing, and why (`message`: never a URL's path or a key).
    PushRefused { kind: crate::push::PushKind, message: String },
    // ---- The phone companion's supervisor side (FEATURE_REMOTE_LINK; crates/kaava-ipc/src/bridge.rs) ----
    /// After [`ClientMsg::WatchLinks`] ([`crate::FEATURE_REMOTE_LINK`]): the Remote Control link
    /// Claude Code drew on session `session_id`'s screen (an OSC 8 hyperlink of the shape
    /// [`crate::bridge::remote_link_matches`] allows), at once for each known and on each change.
    /// Kaava never turns Remote Control on: a session without one has no such message.
    RemoteLink { session_id: SessionId, url: String },
    // ---- The hook feed (M8, FEATURE_HOOKS; crates/kaava-ipc/src/hooks.rs) ----
    /// After [`ClientMsg::WatchHooks`]: session `session_id`'s tab's hook state (the newest
    /// replaces the older, by `seq`). Names, ids and labels only.
    Hook { session_id: SessionId, hook: crate::hooks::HookState },
    /// The reply to [`ClientMsg::AgentReport`] (to the connection that asked only).
    AgentReport(crate::hooks::AgentReport),
    // ---- Missions (FEATURE_MISSIONS; crates/kaava-ipc/src/missions.rs) ----
    /// After [`ClientMsg::WatchMissions`]: a mission, new or changed (the newest replaces it).
    Mission(crate::missions::MissionInfo),
    /// After [`ClientMsg::WatchMissions`]: mission `id` was merged into another or dropped.
    MissionGone { id: u32 },
    /// After [`ClientMsg::WatchCards`]: agent `agent`'s card, new or made again (it went on and
    /// finished again).
    Card(Box<crate::cards::ResultCard>),
    /// The reply to [`ClientMsg::AskDetail`] (to the connection that asked only): `text` absent
    /// once the request closed.
    AskDetail {
        session_id: SessionId,
        ask: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
    },
    /// The reply to [`ClientMsg::HooksStatus`], and again to watchers when it changes.
    HooksStatus(crate::hooks::HooksStatus),
    /// The reply to [`ClientMsg::HooksTest`].
    HooksTest(crate::hooks::HooksTest),
    // ---- Starting a session from the phone (FEATURE_PHONE_START; crates/kaava-ipc/src/phone_start.rs) ----
    /// The reply to [`ClientMsg::StartOptions`], and again on each change of the setting.
    StartOptions(crate::phone_start::StartOptions),
    /// A tab started (or resumed: `from`, the ended tab) from a phone: the reply to
    /// [`ClientMsg::StartSession`] or [`ClientMsg::ResumeSession`], and sent to every other client
    /// that loaded its state (the desktop makes its tab, "Started from phone (device)").
    PhoneStarted {
        session: SessionInfo,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<SessionId>,
    },
    /// [`ClientMsg::StartSession`] or [`ClientMsg::ResumeSession`] started nothing, and why.
    StartRefused {
        reason: crate::phone_start::StartRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<SessionId>,
        /// `rate_limited`: when the next start may go (Unix ms).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retry_at: Option<u64>,
        /// `not_resumable`: the Resume check that refused it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resume: Option<ResumeRefusal>,
    },
    /// The reply to [`ClientMsg::Conversations`]: folder `cwd`'s conversations, newest first. Their
    /// prompts are for the picker only (never kept, never sent to the phone).
    Conversations { cwd: String, conversations: Vec<crate::Conversation> },
    // ---- Playbooks and their runs (the controller plan, M2.1-M2.3; FEATURE_PLAYBOOKS; playbooks.rs) ----
    /// The reply to [`ClientMsg::Playbooks`], `playbook_save` and `playbook_delete`.
    Playbooks { list: Vec<crate::playbooks::PlaybookInfo> },
    /// A playbook was not saved (or not previewed), and why: `line` (1-based) and `column` where
    /// the text is wrong, when it is the text.
    PlaybookRefused {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
        message: String,
    },
    /// The reply to [`ClientMsg::RunCheck`]: the preview, as [`ClientMsg::RunStart`] would start it.
    /// `new_tabs`: how many new tabs it starts.
    RunPlan {
        plan_id: String,
        project: String,
        name: String,
        goal: String,
        steps: Vec<crate::playbooks::PlannedStep>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        shared_copy: Vec<crate::playbooks::SharedCopy>,
        new_tabs: u8,
    },
    /// After [`ClientMsg::WatchRuns`] (and in reply to the run messages): a run as it stands
    /// (boxed: one of the larger messages).
    Run { run: Box<crate::playbooks::RunInfo> },
    /// Run `run_id` ended, and why.
    RunEnded { run_id: String, reason: crate::playbooks::RunEndReason },
    /// The reply to [`ClientMsg::PlaybookReply`]: the block's `text` and when it was written
    /// (`at`), none yet without them; checked by the one parser, its error's `line`, `column` and
    /// `message` when it doesn't parse. Nothing is saved or run.
    PlaybookReply {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// The reply to [`ClientMsg::TeamReply`]: the block's `text` and when it was written, and the
    /// team it holds once the one parser took it whole (`team`), else its error's `line`, `column`
    /// and `message`. Nothing is saved or run.
    TeamReply {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team: Option<Box<crate::playbooks::TeamSpec>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// A run message did nothing, and why.
    RunRefused {
        reason: crate::playbooks::RunRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    // ---- Pairing a phone (FEATURE_PHONE_PAIR; crates/kaava-ipc/src/phone_pair.rs) ----
    /// After [`ClientMsg::PhoneDevices`]: the paired devices, never a key.
    PhoneDevices { devices: Vec<crate::phone_pair::DeviceInfo> },
    /// The reply to [`ClientMsg::PairStart`], to that connection only: the QR's secret (base64url)
    /// and the typed code, good until `expires_at` (Unix ms), [`crate::phone_pair::PAIR_TRIES`]
    /// tries and one use. `port`: the bridge's loopback port (Tailscale Serve points at it).
    PairOffer { offer_id: String, secret: crate::phone_pair::SecretB64, code: crate::phone_pair::SecretB64, expires_at: u64, port: Option<u16> },
    /// A phone finished the handshake for `offer_id`: `sas`, the six digits its screen shows too;
    /// `name`, the one it suggests. Waits for Pair or Cancel until `until` (Unix ms).
    PairPending { offer_id: String, sas: String, name: String, suite: crate::phone_pair::Suite, until: u64 },
    /// The pairing `offer_id` ended, and why.
    PairEnded { offer_id: String, reason: crate::phone_pair::PairEnd },
    /// A pairing message did nothing, and why.
    PairRefused {
        reason: crate::phone_pair::PairRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offer_id: Option<String>,
    },
    // ---- The Tailscale transport (FEATURE_PHONE_SERVE; crates/kaava-ipc/src/phone_serve.rs) ----
    /// After [`ClientMsg::PhoneServe`]: what the check found. `port`, the bridge's loopback port
    /// (none while Phone is off); `moved_from`, the port it had before, when that was taken and the
    /// bridge chose another (Serve must be pointed at the new one).
    PhoneServe {
        serve: crate::phone_serve::ServeState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        moved_from: Option<u16>,
    },
    // ---- Web Push to the installed phone app (FEATURE_PHONE_PUSH; crates/kaava-ipc/src/phone_push.rs) ----
    /// After [`ClientMsg::PhonePush`]: the PC's VAPID key and whether this device's subscription
    /// is kept, or why the message changed nothing.
    PhonePush(crate::phone_push::PhonePushState),
    // ---- Per-agent models through approved subagent files (FEATURE_AGENT_FILES) ----
    /// The project's agent files: those Kaava wrote that are there now as it wrote them (`files`),
    /// its recorded writes (newest first), and, after a write, what became of the lead's
    /// `effortLevel` (`setting`, in words). `effort_back`: the write whose `effortLevel` change can
    /// be put back on its own (the key still holds what it wrote): Stop using them offers it.
    AgentFiles {
        project: String,
        files: Vec<String>,
        writes: Vec<crate::agent_files::AgentFilesWrite>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        setting: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort_back: Option<i64>,
    },
    /// The reply to [`ClientMsg::AgentFilesPreview`]: the change, for the user to approve.
    AgentFilesPreview { preview: Box<crate::agent_files::AgentFilesPreview> },
    /// Why agent files were not previewed or written (`message` in words).
    AgentFilesRefused { reason: crate::agent_files::AgentFilesRefusal, message: String },
    // ---- The Windows notification, shown by the supervisor ([`crate::FEATURE_OS_NOTIFY`]) ----
    /// The reply to [`ClientMsg::OsNotifyStatus`] and [`ClientMsg::OsNotifyShortcut`]: whether the
    /// switch is on, and the shortcut Windows needs before it shows Kaava's toasts. `message`: why
    /// the change asked for was not made (the shortcut as it is follows).
    OsNotify {
        on: bool,
        shortcut: crate::os_notify::OsShortcut,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// A Kaava toast was clicked while on screen: open session `session_id`'s tab (and come to the
    /// front, as Windows allows after that click). Sent only to desktop connections.
    NotifyOpen { session_id: SessionId },
    // ---- The Chief of Staff (FEATURE_COS; crates/kaava-ipc/src/cos.rs) ----
    /// After [`ClientMsg::CosFolder`], [`ClientMsg::WatchCos`] (and at each change), or a setting:
    /// what the folder holds, read-only (boxed: one of the larger messages).
    Cos { cos: Box<crate::cos::CosState> },
    /// The reply to [`ClientMsg::QuestionsReply`]: the block's `text` and when it was written
    /// (`at`), none yet without them; the round (`block`) once it parsed whole and within the
    /// limits, else its error's `line`, `column` and `message` (the panel then says to answer in
    /// the tab).
    QuestionsReply {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        block: Option<Box<crate::cos::QuestionsBlock>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// The reply to [`ClientMsg::SpawnFacts`] ([`crate::cos::FEATURE_SMART`]): the Agent calls
    /// read, oldest first (at most [`crate::cos::MAX_SPAWN_FACTS`]; `more` counts the rest), and
    /// whether a transcript was found at all.
    SpawnFacts {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        spawns: Vec<crate::cos::SpawnFact>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: u32,
        #[serde(default, skip_serializing_if = "is_false")]
        found: bool,
    },
    /// The live agent teams ([`crate::agent_teams::FEATURE_AGENT_TEAMS`]), whole, to each
    /// `watch_agent_teams` connection: at its watch and after each change. Their task status "can
    /// lag" (Claude's own words); the files' format is assumed until a recording confirms it.
    AgentTeams {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        teams: Vec<crate::agent_teams::AgentTeam>,
    },
    // ---- Change requests and mockups (FEATURE_MOCKUPS; crates/kaava-ipc/src/mockups.rs) ----
    /// The reply to [`ClientMsg::InboxStage`] or [`ClientMsg::CaptureHand`]: the staged file (its
    /// `id`, its path in Kaava's inbox, sha256, size, type and, from its header, its pixel size), or
    /// `refused` with why and nothing staged. `name` is the request's, so the sheet finds its row.
    InboxStaged {
        project: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<crate::mockups::MockupFileKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        w: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        h: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<crate::mockups::InboxRefusal>,
    },
    /// A project's staged files, with each `cos` build and after a remove: staged, or copied (and
    /// where).
    InboxState {
        project: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        entries: Vec<crate::mockups::InboxEntry>,
    },
    /// The reply to [`ClientMsg::ImageRead`]: an image's bytes (`data`, base64) with its type and
    /// pixel size, an HTML mockup as `text`, or `refused` with why.
    Image {
        project: String,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mime: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        w: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        h: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<crate::mockups::ImageRefusal>,
    },
    /// The reply to [`ClientMsg::Capture`]: the sealed capture's `id`, when (Unix ms) and its pixel
    /// size, or `refused` with why and nothing started (or nothing kept).
    Captured {
        project: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        w: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        h: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<crate::mockups::CaptureRefusal>,
    },
    // ---- ACP agents (FEATURE_ACP; acp.rs) ----
    /// The reply to [`ClientMsg::AcpSessions`]: the live ACP sessions, and the ended ones kept.
    AcpSessions { list: Vec<crate::acp::AcpInfo>, ended: Vec<crate::acp::AcpEnded> },
    /// One ACP session now: the reply to [`ClientMsg::AcpStart`] and [`ClientMsg::AcpResume`], and
    /// each change, to every connection that sent [`ClientMsg::AcpSessions`].
    AcpSession { info: crate::acp::AcpInfo },
    /// The reply to an [`ClientMsg::AcpStart`] (or [`ClientMsg::AcpResume`]) that started nothing.
    AcpRefused {
        agent: String,
        reason: crate::acp::AcpStartRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// Session `id`'s events from `seq` on (the first one's number). `truncated_before`: the ring
    /// no longer holds those before it (a client starts from it).
    AcpEvents {
        id: SessionId,
        seq: u64,
        events: Vec<crate::acp::AcpEvent>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        truncated_before: Option<u64>,
    },
    /// What prompt `prompt_id` became.
    AcpReceipt {
        id: SessionId,
        prompt_id: String,
        state: crate::acp::AcpReceiptState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<crate::acp::AcpActRefusal>,
    },
    /// The reply to [`ClientMsg::AcpAnswer`]: the user's answer is on its way to the agent.
    AcpAnswered { id: SessionId, request_id: String },
    AcpAnswerRefused { id: SessionId, request_id: String, reason: crate::acp::AcpAnswerRefusal },
    /// An act on session `id` (`op`: the message's type) was refused, and nothing was sent.
    AcpActRefused { id: SessionId, op: String, reason: crate::acp::AcpActRefusal },
    /// The reply to [`ClientMsg::AcpList`] (`refused`: not offered, or the agent failed).
    AcpConversations {
        agent: String,
        cwd: String,
        list: Vec<crate::acp::AcpConversation>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<crate::acp::AcpActRefusal>,
    },
    // ---- New project (FEATURE_PROJECT_CREATE; crates/kaava-ipc/src/new_project.rs) ----
    /// The reply to [`ClientMsg::ProjectCreate`]: folder `path` was made, `git` whether `git init`
    /// ran in it, `binder_id` the project it is now (absent: it could not be added), and `files` the
    /// files copied in, relative to it with `/` (plans first, in the order sent; then the mockups'
    /// index).
    ProjectCreated {
        path: String,
        git: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        binder_id: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
    },
    /// The reply to [`ClientMsg::ProjectCreate`] that made nothing, or (`incomplete`) a folder made
    /// whose files or project could not all follow. `path`: the folder it is about; `detail`: words
    /// for the sheet (never a secret: a file name, git's first line).
    ProjectCreateRefused {
        reason: crate::new_project::CreateRefusal,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    // ---- Run plan… (FEATURE_PLAN_FIND; crates/kaava-ipc/src/plan_find.rs) ----
    /// The reply to [`ClientMsg::PlanFind`]: folder `path`'s plan files, newest first (at most
    /// [`crate::plan_find::FOUND_MAX`], `more` past that), and its shape from its file list.
    PlanFound {
        path: String,
        files: Vec<crate::plan_find::FoundPlan>,
        #[serde(default, skip_serializing_if = "is_zero")]
        more: u32,
        repo: crate::plan_find::RepoShape,
    },
    /// ([`FEATURE_SPAWN_REQ`]) The answer to [`ClientMsg::Request`] `req`: its `spawned`, `error` or
    /// `resume_refused`. Anything else the spawn brings (`worktree_ignore`) comes alone, after it.
    Answer { req: u64, msg: Box<ServerMsg> },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) `remote_input` `id` was written to the tab's program.
    RemoteInputOk { id: String },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) Nothing of `remote_input` `id` was written, and why.
    RemoteInputRefused { id: String, reason: crate::RemoteRefusal },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) A tab's screen, or what changed on it.
    View(Box<crate::RemoteView>),
    /// ([`crate::FEATURE_PHONE_REMOTE`]) No view of `session_id`: `off`, `no_session`, or `ended` (a
    /// tab with no screen to show).
    ViewRefused { session_id: SessionId, reason: crate::RemoteRefusal },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) In a session's stream, where its output starts to be for this
    /// size: a phone holds it (`phone`), or it is the PC's again. Also the answer to a `resize`
    /// that was only kept, because a phone holds the size.
    Sized {
        session_id: SessionId,
        cols: u16,
        rows: u16,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        phone: bool,
    },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) `size_take` changed nothing, and why.
    SizeRefused { session_id: SessionId, reason: crate::RemoteRefusal },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) Milliseconds since anyone used the PC's keyboard or mouse.
    PcUse { idle_ms: u64 },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The desktop's projects and tab names, without folders.
    Workspace(crate::RemoteWorkspace),
    /// ([`crate::FEATURE_PHONE_REMOTE`]) What session `session_id` runs and is doing, by the
    /// supervisor's own reading: `agent` (`claude`, `codex`) in it now, typed at a shell's prompt
    /// too, its state, and since when (Unix ms). Neither: a plain shell.
    TabState {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<crate::RemoteState>,
        since: u64,
        /// The agents it sent out that still work (absent: none): its turn is over, the job is not.
        #[serde(default, skip_serializing_if = "is_zero")]
        helpers: u32,
    },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) `answer` absent: none is known.
    LastAnswer {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer: Option<Box<crate::RemoteAnswer>>,
    },
    /// ([`crate::FEATURE_PHONE_TALK`]) `talk` absent: no conversation is known.
    Talk {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        talk: Option<Box<crate::RemoteTalk>>,
    },
    /// ([`crate::FEATURE_PHONE_STEPS`]) `detail` absent: the call is not in that conversation now.
    TalkStep {
        session_id: SessionId,
        conv: String,
        step: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<Box<crate::RemoteStep>>,
    },
    /// ([`crate::FEATURE_SENT_RUNS`]) `talk` absent: no such run is known now.
    SentTalk {
        session_id: SessionId,
        run: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        talk: Option<Box<crate::RemoteTalk>>,
    },
    /// ([`crate::FEATURE_PHONE_SHELLS`]) `shell` absent: its prompt says nothing of its commands.
    ShellCommands {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shell: Option<Box<crate::RemoteShell>>,
    },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) A phone started a tab in project `project`: to that phone, and
    /// to the desktop, which makes it a tab.
    RemoteStarted { id: String, project: String, session: Box<SessionInfo> },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) Nothing was started, and why.
    RemoteStartRefused { id: String, reason: crate::RemoteRefusal },
    /// ([`crate::FEATURE_PHONE_TASKS`]) What task `task` changed (its `tree` left out: a phone brings
    /// nothing in), or why it can't be read, in a plain sentence without a folder; `gone`: its copy's folder is no longer there.
    TaskSeen {
        task: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        changes: Option<Box<crate::TaskChanges>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        gone: bool,
    },
    /// ([`crate::FEATURE_PHONE_TASKS`]) The answer to [`ClientMsg::TaskGive`]: the task given, or
    /// why none was.
    TaskGiven {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<crate::RemoteRefusal>,
    },
    /// ([`crate::FEATURE_PHONE_TASKS`]) To the desktop: a phone gives a task. Answered
    /// [`ClientMsg::TaskTaken`] with the same `ask`.
    TaskAsked { ask: u64, session_id: SessionId, agent: String, text: String },
    /// ([`crate::FEATURE_PHONE_DUO`]) The answer to [`ClientMsg::DuoStart`]: begun, or refused, with the
    /// desktop's own reason in `why` when it was the desktop that refused.
    DuoStarted {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<crate::RemoteRefusal>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    /// ([`crate::FEATURE_PHONE_DUO`]) To the desktop: a phone's [`ClientMsg::DuoStart`]. Answered
    /// [`ClientMsg::DuoTaken`] with the same `ask`.
    DuoAsked {
        ask: u64,
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        with: Option<SessionId>,
        kind: crate::DuoKind,
        text: String,
    },
    /// ([`crate::FEATURE_PHONE_DUO`]) To the desktop: a phone's [`ClientMsg::DuoStop`].
    DuoStopAsked { run: u64 },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) A phone closed the tab: it is gone from the supervisor.
    RemoteClosed { session_id: SessionId },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The phone may go on; `pin`: a PIN is set.
    RemoteUnlocked { pin: bool },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) The PIN is needed: `tries` left (0: locked out).
    RemoteLocked { tries: u8 },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) A [`ClientMsg::RemotePin`] that changed nothing, and why;
    /// `tries` left (0: this phone is locked out now).
    RemotePinRefused { reason: PinRefusal, tries: u8 },
    /// ([`crate::FEATURE_PHONE_PHOTOS`]) The picture sent as `id` is kept as `photo`, or why not.
    PhotoKept {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        photo: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refused: Option<crate::RemoteRefusal>,
    },
    /// ([`FEATURE_LINKS_TOLD`]) After [`ClientMsg::WatchLinks`]: every link there is now has been told. A
    /// session not among them has none.
    LinksTold,
    /// ([`crate::FEATURE_PHONE_REMOTE`]) To the desktop: the phones connected now, by name, and whether a
    /// PIN is set.
    RemotePhones {
        names: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pin: bool,
    },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) To a phone: Kaava Remote is off here (`watch_workspace`'s answer
    /// then), or has just been switched off.
    RemoteOff,
    /// ([`crate::FEATURE_PHONE_REMOTE`]) What phones did, the newest first.
    RemoteLog { entries: Vec<crate::RemoteDid> },
    /// ([`crate::FEATURE_PHONE_REMOTE`]) To the desktop: a phone just did this; an entry with the `id` of
    /// an earlier one takes its place.
    RemoteDid(crate::RemoteDid),
}
