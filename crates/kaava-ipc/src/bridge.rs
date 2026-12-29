//! The phone companion's supervisor side and its channel (`docs/plans/2026-11-27-phone-companion.md`,
//! §2.9, §4.1 and §4.2). In a file of its own (as `push.rs`), so `messages.rs` holds only the
//! variants.
//!
//! - **The bridge's role** ([`FEATURE_BRIDGE_ROLE`]): `kaava-bridge` says `hello { token, role:
//!   "bridge" }`. From then on the supervisor takes only what [`rule`] allows on that connection,
//!   and checks each action again for the role (`server.rs`): one recipient, `hold`, no leading `/`,
//!   `!` or `#` for `compose`; `seen_to` for `review_approve`; `load_state` for the desktop's tabs
//!   only; `watch_plan` only for a folder a session works in. Anything else is answered `error` [`NOT_ALLOWED_FOR_ROLE`] and nothing happens.
//! - **The Remote Control link** ([`FEATURE_REMOTE_LINK`]): `remote_link { session_id, url }` to
//!   every `watch_links` connection, for a link of the shape [`remote_link_matches`] allows.
//! - **The phone's channel** ([`PhoneMsg`], [`PhoneServerMsg`]): what the PWA and the bridge say
//!   to each other besides the supervisor's own messages, which go through as they are.

use serde::{Deserialize, Serialize};

use crate::{ClientMsg, SessionId};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands `hello`'s `role`
/// ([`Role::Bridge`]), `review_approve`'s `seen_to` and [`crate::ServerMsg::ReviewRefused`].
pub const FEATURE_BRIDGE_ROLE: &str = "bridge_role";
/// In [`crate::ServerMsg::Welcome`]'s `features`: `watch_links` connections are also sent
/// [`crate::ServerMsg::RemoteLink`].
pub const FEATURE_REMOTE_LINK: &str = "remote_link";
/// The `error` message a message the connection's role doesn't allow is answered with.
pub const NOT_ALLOWED_FOR_ROLE: &str = "not allowed for this role";
/// What the bridge tells a phone of any other `error` from the supervisor: a fixed reason, never
/// the supervisor's own text (which can name a path).
pub const REFUSED_BY_PC: &str = "the PC refused this";
/// The longest Remote Control link kept, in bytes.
pub const MAX_REMOTE_LINK: usize = 2048;

/// A connection's role, said in its `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// `kaava-bridge.exe`, for the phone companion: [`rule`]'s allow-list.
    Bridge,
}

/// Why an Approve with `seen_to` was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewRefusal {
    /// The transcript has grown since the review the user saw: "S02 did more since you looked".
    Stale,
    /// No review of that time was built for this session in this run (or no such session).
    Unknown,
}

/// What the bridge's role may do with a message ([`rule`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Read-only: a view of the workspace (the phone sends it as it is).
    Read,
    /// One of the five actions (§2.6), checked again for the role. The phone sends it inside
    /// [`PhoneMsg::Act`], never as it is.
    Act,
    /// The phone's own setting for itself (Web Push, Task 10: `phone_push`). The phone sends it as
    /// it is, but the bridge passes it on only from a channel whose handshake proved a paired
    /// device, rebuilt with that device; the supervisor takes it from the bridge's role only.
    Own,
    /// Kaava Remote ([`crate::remote`]): seeing and driving a tab. The phone sends it as it is, from
    /// a paired device's channel only; the supervisor takes it only while
    /// [`crate::PHONE_REMOTE_SETTING`] is on.
    Drive,
    /// Never from the bridge.
    Refused,
}

/// The bridge's allow-list (§2.9). An exhaustive `match` with no wildcard: a new `ClientMsg`
/// variant doesn't build until it is listed here, refused or not.
pub fn rule(msg: &ClientMsg) -> Rule {
    use ClientMsg as M;
    match msg {
        // Sessions, chips, projects; status.ts's inputs; the review cards; collisions; Peek; the
        // quota meter; push.
        M::List
        | M::LoadState { .. }
        | M::WatchSignals
        | M::WatchLinks
        | M::WatchSpy
        | M::SpyDetail { .. }
        | M::WatchReviews
        | M::ReviewOpen { .. }
        | M::ReviewClose { .. }
        | M::WatchCollisions
        | M::TouchedFiles { .. }
        | M::PeekStart { .. }
        | M::PeekStop { .. }
        | M::WatchUsage
        | M::WatchTriggers
        // The hook feed (M8): labels only. Its reports, details, status and test are the PC's own.
        | M::WatchHooks => Rule::Read,
        M::AgentReport { .. } | M::AskDetail { .. } | M::HooksStatus | M::HooksTest => Rule::Refused,
        // Missions: only the desktop acts on them.
        M::RenameMission { .. } | M::MergeMissions { .. } | M::SplitMission { .. } => Rule::Refused,
        // Start from phone (phone_start.rs): what may be started, while the setting is on.
        M::StartOptions => Rule::Read,
        // The Build Map's summary on the phone (Task 8, changed 2026-11-27): a project's plan,
        // read-only, only for a folder some session of the PC works in (the role's own rule,
        // `folder`); the bridge passes on the phase and task counts and the task names, nothing of
        // the plan's history, commits or file.
        M::WatchPlan { .. } | M::UnwatchPlan { .. } => Rule::Read,
        // The five actions: Approve, Interrupt, Hold and Release, a message, and its cancel.
        M::ReviewApprove { .. } | M::Interrupt { .. } | M::SetHold { .. } | M::Compose { .. } | M::CancelHeld { .. } => Rule::Act,
        // Start from phone's two (phone_start.rs): a new session in a project, and Resume. Each
        // goes on to the supervisor's own checks, the setting first.
        M::StartSession(_) | M::ResumeSession(_) => Rule::Act,
        // Web Push (Task 10): the phone's own subscription, for its own paired device only.
        M::PhonePush(_) => Rule::Own,
        // Kaava Remote: typing, checked on the PC against what the user saw. `input` itself stays
        // refused below, so no bridge mistake becomes unchecked typing.
        M::RemoteInput(_) | M::PhotoPut { .. } | M::ViewOpen { .. } | M::ViewAck { .. } | M::ViewScroll { .. } | M::ViewClose { .. } | M::SizeTake { .. } | M::SizeRelease { .. } | M::PcUse => Rule::Drive,
        M::WatchWorkspace | M::LastAnswer { .. } | M::Talk { .. } | M::TalkStep { .. } | M::ShellCommands { .. } | M::RemoteStart { .. } | M::RemoteClose { .. } => Rule::Drive,
        // A tab's tasks: seeing what one changed, and giving one, by the desktop's own numbers. Never a
        // folder, and never `spawn_task`, `task_bring` or `task_remove` themselves.
        M::TaskSee { .. } | M::TaskGive { .. } => Rule::Drive,
        // A critique or a discussion: asked of the desktop's window, which decides.
        M::DuoStart { .. } | M::DuoStop { .. } => Rule::Drive,
        // Missions' titles are on the phone while Kaava Remote is on (the user, 2026-12-21), never in
        // an alert. What the desktop says of its workspace is its own to say.
        M::WatchMissions => Rule::Drive,
        M::Workspace(_) | M::RemoteLog { .. } => Rule::Refused,
        // Result cards: reports and file names stay on the PC.
        M::WatchCards => Rule::Refused,
        // What another agent's run did (a lead's Codex): the PC's to show.
        M::SentTalk { .. } => Rule::Refused,
        M::RemoteUnlock { .. } | M::RemotePin { .. } => Rule::Drive,
        // The bridge's own word: the relay passes no phone's on.
        M::RemoteDevice { .. } => Rule::Own,
        // Authentication happens once, before any rule.
        M::Hello { .. }
        // Input and output.
        | M::Attach { .. }
        | M::Detach { .. }
        | M::Input { .. }
        | M::Resize { .. }
        | M::Focus { .. }
        | M::Pause { .. }
        | M::Resume { .. }
        // Lifecycle. A spawn with a shell profile's `command` above all (kaava_ipc::shell): the phone
        // never chooses a program for the PC to run.
        | M::Spawn { command: Some(_), .. }
        | M::Spawn { command: None, .. }
        | M::Kill { .. }
        | M::Shutdown
        | M::ResumeCheck { .. }
        | M::ResumeAgent { .. }
        | M::SpawnIsolated { .. }
        | M::IsolateCheck { .. }
        | M::Isolate { .. }
        | M::Reopen { .. }
        // Settings and storage.
        | M::SaveWindow { .. }
        | M::SaveLayout { .. }
        | M::SetSetting { .. }
        | M::Flush
        | M::SetSaveScreen { .. }
        | M::SetProjectSaveScreens { .. }
        | M::ClearSaved { .. }
        | M::IgnoreWorktrees { .. }
        | M::SetUsageSetting { .. }
        | M::TimelineKeeps { .. }
        | M::SetTimelineKeeps { .. }
        // Send now, Not now, the brief, the repo, the timeline, the plan, the status line.
        | M::SendHeld { .. }
        | M::CollisionDismiss { .. }
        | M::Brief { .. }
        | M::WatchRepo { .. }
        | M::UnwatchRepo { .. }
        | M::RepoView { .. }
        | M::TimelineOpen { .. }
        | M::TimelineAt { .. }
        | M::TimelineClose { .. }
        | M::PlanVersion { .. }
        // The Build Map's timeline, a task's files and its source (the controller plan, M2.6-M2.8).
        | M::PlanHistory { .. }
        | M::PlanTaskFiles { .. }
        | M::SetPlanSource { .. }
        // A project folder's planning files (planning presets for an existing project).
        | M::PlanSurvey { .. }
        | M::StatuslineSnippet
        // Binders, profiles and the key store, push channels' settings.
        | M::WatchBinders
        | M::SaveBinder { .. }
        | M::SetBinderOpen { .. }
        | M::MoveTab { .. }
        | M::ForgetBinder { .. }
        | M::WatchWorktrees { .. }
        | M::UnwatchWorktrees { .. }
        | M::Profiles
        | M::ProfileSave { .. }
        | M::ProfileDelete { .. }
        | M::ProjectProfile { .. }
        | M::SecretSet { .. }
        | M::SecretDelete { .. }
        | M::ProfileTemplates
        | M::ProfileFolder { .. }
        // Shell profiles' suggestions (a read of the PC's Windows Terminal settings): the PC's alone.
        | M::ShellSuggestions
        // A project's model and effort, and the approved write to its Claude settings: the PC's
        // alone (an approval is the user's, at the PC).
        | M::ProjectModels { .. }
        | M::ProjectModelSet { .. }
        | M::ClaudeSettingPreview { .. }
        | M::ClaudeSettingWrite { .. }
        // Per-agent subagent files ("Decided 2026-11-28"): an approval is the user's, at the PC.
        | M::AgentFiles { .. }
        | M::AgentFilesPreview { .. }
        | M::AgentFilesWrite { .. }
        | M::Agents
        | M::SpawnAgent { .. }
        // A helper started for a tab: the PC's alone.
        | M::SpawnReview { .. }
        // A task in its own copy, and what comes of it: the PC's alone.
        | M::SpawnTask { .. }
        | M::TaskLook { .. }
        | M::TaskBring { .. }
        | M::TaskRemove { .. }
        // What changed in a project, with its diff: the PC's alone.
        | M::Work { .. }
        // The desktop's answer to a phone's task.
        | M::TaskTaken { .. }
        | M::DuoTaken { .. }
        | M::PushChannels
        | M::PushSave { .. }
        | M::PushKey { .. }
        | M::PushTest { .. }
        // Playbooks and their runs (the controller plan, M2.2): the PC's alone for now, every one,
        // `watch_runs` too (no step is sent from the phone: CP3).
        | M::Playbooks
        | M::PlaybookSave { .. }
        | M::PlaybookDelete { .. }
        | M::RunCheck { .. }
        | M::RunStart { .. }
        | M::RunSpawn { .. }
        | M::RunSkip { .. }
        | M::RunRetarget { .. }
        | M::RunEnd { .. }
        | M::PlaybookReply { .. }
        // Team Builder's Describe reader: the PC's alone.
        | M::TeamReply { .. }
        // The Windows notification's shortcut (Task 9): the PC's alone (a file in its Start menu).
        | M::OsNotifyStatus { .. }
        | M::OsNotifyShortcut { .. }
        | M::WatchRuns
        // Kaava's conversation picker: the PC's alone (its prompts never reach the phone).
        | M::Conversations { .. }
        | M::ResumeIn { .. }
        // Pairing and the device list (phone_pair.rs, Task 6): the desktop's alone. A phone never
        // pairs itself, lists, revokes or unpairs a device through the channel.
        | M::PhoneDevices
        | M::PairStart
        | M::PairConfirm { .. }
        | M::PairCancel { .. }
        | M::PhoneRevoke { .. }
        | M::PhoneUnpairAll
        // The Tailscale check (Task 7): the desktop's alone; a phone learns nothing of the PC's set-up.
        | M::PhoneServe
        // Send test to a phone (Task 10): the desktop's alone.
        | M::PhonePushTest { .. }
        // The Chief of Staff (its plan, §5): refused by default, every one. The settings, the
        // questions reader and the dismissals are the PC's alone; the watch too until the phone has
        // a view of it (with the folder rule `watch_plan` has, and a summary in the relay).
        | M::CosFolder { .. }
        | M::SetCosFolder { .. }
        | M::WatchCos { .. }
        | M::UnwatchCos { .. }
        | M::QuestionsReply { .. }
        | M::OfferDismiss { .. }
        // Smart mode's drill-down (Part S): a read of a PC tab's transcripts, the PC's alone.
        | M::SpawnFacts { .. }
        // Agent teams (the controller plan, M3.1): a read of Claude's folder, the PC's alone.
        | M::WatchAgentTeams
        | M::UnwatchAgentTeams
        // The Spy's batched states (SM1): the page's alone; the phone watches as `watch_spy`.
        | M::WatchSpyBatched
        // A reader's features (the change-request plan, CM-A1): the bridge's connection reads plans
        // for the phone, whose Build Map reads a plan with `reopened` or `cancelled` only once lane
        // CM-B's phone change lands; until then the phone is sent plans as before.
        | M::ClientFeatures { .. }
        // Change requests and mockups (their plan, §5): refused, every one, as every Chief of
        // Staff message is; the relay forwards none of their replies.
        | M::InboxStage { .. }
        | M::InboxRemove { .. }
        | M::ImageRead { .. }
        | M::CaptureAllow { .. }
        | M::Capture { .. }
        | M::CaptureHand { .. }
        // ACP agents (the ACP plan, §4): every one refused for now, reads included. The plan's Task
        // X8 makes `acp_sessions` and `acp_watch` reads and, behind its own phone setting (off by
        // default), `acp_answer` an act; until then the phone neither sees nor answers an ACP
        // session, and the relay forwards none of their replies.
        | M::AcpSessions
        | M::AcpStart { .. }
        | M::AcpWatch { .. }
        | M::AcpUnwatch { .. }
        | M::AcpPrompt { .. }
        | M::AcpCancel { .. }
        | M::AcpClose { .. }
        | M::AcpSetMode { .. }
        | M::AcpAuthenticate { .. }
        | M::AcpAnswer { .. }
        | M::AcpResume { .. }
        | M::AcpList { .. }
        // New project (docs/plans/2026-11-29-new-project.md): it makes a folder on the PC and runs
        // `git init` there, on the user's click at the PC only; the phone never can.
        | M::ProjectCreate { .. }
        // Run plan… (the walkthrough): a read of a PC folder's plan files and shape, the PC's alone.
        | M::PlanFind { .. }
        // A spawn wrapped for its answer's id: the PC's own tabs (the phone starts sessions by
        // `start_session`).
        | M::Request { .. } => Rule::Refused,
    }
}

/// The only `load_state` client the bridge may read: the desktop's own tabs, so the phone's S02 is
/// the PC's S02.
pub const BRIDGE_STATE_CLIENT: &str = "desktop";

/// Why a message from the phone can't go to an agent (the bridge role's compose rules, §2.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComposeRefusal {
    /// Not exactly one recipient.
    OneRecipient,
    /// `hold` was false: Send now stays on the PC.
    MustHold,
    /// The text starts (after any white space) with `/`, `!` or `#`: a command, not a message.
    Command,
}

/// The bridge role's own compose rules, on top of the composer's (MC2, MC3), which still apply.
pub fn bridge_compose(to: &[SessionId], text: &str, hold: bool) -> Result<(), ComposeRefusal> {
    if to.len() != 1 {
        return Err(ComposeRefusal::OneRecipient);
    }
    if !hold {
        return Err(ComposeRefusal::MustHold);
    }
    if text.trim_start().starts_with(['/', '!', '#']) {
        return Err(ComposeRefusal::Command);
    }
    Ok(())
}

/// Whether `url` has Remote Control's shape (CP13), strictly: `https://claude.ai/code/...`, the
/// host exactly `claude.ai` (no port, no user, any case of the scheme and host), a path under
/// `/code/` with something after it, at most [`MAX_REMOTE_LINK`] bytes, and nothing but visible
/// ASCII. A near miss (`claude.ai.example.com`, `http:`, another path) is no link. The exact shape
/// is confirmed by H-P1.
pub fn remote_link_matches(url: &str) -> bool {
    if url.len() > MAX_REMOTE_LINK || !url.bytes().all(|b| b.is_ascii_graphic()) {
        return false;
    }
    let Some(scheme_end) = url.find("://") else { return false };
    if !url[..scheme_end].eq_ignore_ascii_case("https") {
        return false;
    }
    let rest = &url[scheme_end + 3..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if !rest[..host_end].eq_ignore_ascii_case("claude.ai") {
        return false;
    }
    let path = &rest[host_end..];
    path.strip_prefix("/code/").is_some_and(|tail| !tail.is_empty() && !tail.starts_with(['/', '?', '#']) && !path.contains("/../") && !path.ends_with("/.."))
}

// ---- The phone's channel (§4.2): inside the encrypted channel, bridge <-> PWA ----

/// The channel's protocol version: a phone or a bridge of another major version is told to
/// update, and nothing more ([`PhoneRefusal`]).
pub const PHONE_PROTOCOL: u32 = 1;
/// The longest [`PhoneMsg::Act`] `id`, in bytes (`A-Z a-z 0-9 - _ .`).
pub const MAX_ACT_ID: usize = 64;

/// The phone's own messages to the bridge. Besides these, the phone sends the supervisor's
/// [`ClientMsg`] reads ([`Rule::Read`]) as they are; an action ([`Rule::Act`]) only inside
/// [`PhoneMsg::Act`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PhoneMsg {
    /// The channel's first message. Answered by [`PhoneServerMsg::WelcomePhone`] or
    /// [`PhoneServerMsg::PhoneRefused`].
    HelloPhone { v: u32, app_version: String },
    /// One of the five actions (§2.6), `msg` a [`Rule::Act`] message, with what the phone showed
    /// when the user confirmed it. Answered by the supervisor's own reply (`reviewed`,
    /// `review_refused`, `interrupted`, `interrupt_refused`, `sessions` with `held`, `receipt`),
    /// or [`PhoneServerMsg::ActRefused`]. Never queued: with no live supervisor connection it is
    /// refused at once.
    Act { id: String, based_on: BasedOn, msg: ClientMsg },
    /// Keepalive (every 25 s in the foreground): answered by [`PhoneServerMsg::Pong`].
    Ping,
}

/// What an action was based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BasedOn {
    pub kind: BasedKind,
    /// `review`: the review's `window.to_at` (the supervisor's `seen_to`). `state`: the session's
    /// revision, as last sent in [`PhoneServerMsg::Rev`].
    pub rev: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BasedKind {
    /// Approve only.
    Review,
    /// Interrupt, Hold and Release, a message, its cancel, a Resume from the phone: the
    /// recipient's state.
    State,
    /// A new session from the phone (phone_start.rs): `rev` counts the `start_options` the bridge
    /// forwarded on this channel, so a sheet shown before the last one is `stale`.
    Options,
}

/// The bridge's own messages to the phone. Besides these, the supervisor's [`crate::ServerMsg`]s
/// of §2.9's list go through as they are (`error` with its text reduced to
/// [`NOT_ALLOWED_FOR_ROLE`] or [`REFUSED_BY_PC`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PhoneServerMsg {
    /// The reply to [`PhoneMsg::HelloPhone`]. `features`: the supervisor's, filtered to what the
    /// bridge forwards.
    WelcomePhone { v: u32, pc_name: String, features: Vec<String>, transport: Transport, pc: PcState },
    /// The other side is of another major version; the channel closes after it.
    PhoneRefused { reason: PhoneRefusal },
    /// Action `id` was not passed on.
    ActRefused { id: String, reason: ActRefusal },
    /// Session `session_id`'s state revision, after each forwarded message that changed it
    /// (`sessions`, `spawned`, `exited`, `signals`): what [`BasedKind::State`] names.
    Rev { session_id: SessionId, rev: u64 },
    /// The PC is going to sleep (its last word, then the channel closes), or is awake.
    Pc { state: PcState, at: u64 },
    Pong,
    // ---- Pairing (Task 6; phone_pair.rs): on a pairing channel only, never on a connection's ----
    /// The pairing handshake finished: the phone shows its six digits and waits for Pair on the
    /// PC. Nothing else is sent on this channel but [`PhoneServerMsg::Paired`] or
    /// [`PhoneServerMsg::PairRefused`], then it closes.
    PairWait,
    /// Pair was pressed: the phone keeps the PC's key and this id, then connects.
    Paired { device_id: String, pc_name: String },
    /// No pairing, and why (the channel closes).
    PairRefused { reason: crate::phone_pair::PairEnd },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Tailscale,
    Relay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PcState {
    Awake,
    Asleep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneRefusal {
    /// The phone is newer: "Update Kaava on the PC".
    UpdatePc,
    /// The phone is older: "Reload the app".
    ReloadApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActRefusal {
    /// What the action was based on is not what the bridge knows now.
    Stale,
    /// Not one of the five actions, or not with that `based_on`.
    NotAllowed,
    /// The bridge has no live supervisor connection: nothing was sent, nothing is queued.
    NotConnected,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_rules_take_one_held_message_that_is_no_command() {
        assert_eq!(bridge_compose(&[2], "run the tests", true), Ok(()));
        assert_eq!(bridge_compose(&[2], "tests: 3/4 passed, #2 failed!", true), Ok(()), "only a leading / ! # counts");
        assert_eq!(bridge_compose(&[], "hi", true), Err(ComposeRefusal::OneRecipient));
        assert_eq!(bridge_compose(&[2, 3], "hi", true), Err(ComposeRefusal::OneRecipient));
        assert_eq!(bridge_compose(&[2], "hi", false), Err(ComposeRefusal::MustHold));
        for t in ["/clear", "!rm -rf x", "#remember", "  /compact", "\n\t!ls"] {
            assert_eq!(bridge_compose(&[2], t, true), Err(ComposeRefusal::Command), "{t:?}");
        }
    }

    #[test]
    fn the_remote_link_shape_is_strict() {
        for ok in ["https://claude.ai/code/session_01AbC", "HTTPS://Claude.AI/code/s?x=1", "https://claude.ai/code/a/b"] {
            assert!(remote_link_matches(ok), "{ok}");
        }
        let long = format!("https://claude.ai/code/{}", "a".repeat(MAX_REMOTE_LINK));
        for bad in [
            "http://claude.ai/code/s",
            "https://claude.ai.example.com/code/s",
            "https://example.com/claude.ai/code/s",
            "https://evil@claude.ai/code/s",
            "https://claude.ai:8443/code/s",
            "https://claude.ai/chat/s",
            "https://claude.ai/code/",
            "https://claude.ai/code//x",
            "https://claude.ai/code/../settings",
            "https://claude.ai/codex/s",
            "https://claude.ai/code/s x",
            "javascript:alert(1)//claude.ai/code/s",
            "",
            long.as_str(),
        ] {
            assert!(!remote_link_matches(bad), "{bad}");
        }
    }
}
