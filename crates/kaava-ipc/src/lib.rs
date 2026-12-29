//! Everything a client needs to reach the Kaava supervisor: wire messages, the
//! output frame codec, the endpoint file, and the supervisor launcher.
//!
//! # Forward compatibility
//!
//! A value an enum doesn't name used to fail the whole message that carried it: a client one
//! version behind (kaava-native, the bridge) dropped a `sessions` list for a third program type,
//! or a review for a new risk. The enums the supervisor *sends* that only describe something
//! (a kind, a state, a level, a source) end in an `Unknown` variant marked `#[serde(other)]`: any
//! value this build doesn't know reads as `Unknown`, and the rest of the message as usual. This
//! build never sends `Unknown` (except where it was already a value of its own: `TaskState`,
//! `ChildState`, `HitWindow`), so the wire is unchanged. A client shows `Unknown` as not known,
//! and never acts on it as if it were a value it knows.
//!
//! These are forward-compatible: [`Program`], [`LinkState`], [`SavedScreen`], [`ChildKind`],
//! [`ChildState`], [`TimelineKind`], the review's `BaseKind`, `Missing`, `Place`,
//! `ChangesUnknown`, `RiskKind` and `ReviewState`, [`CollisionLevel`], [`ClearReason`],
//! [`RepoOp`], [`CheckState`], [`NoForecast`], [`UsageWarn`], [`HitWindow`], [`CeilingFrom`],
//! [`OtherKind`], [`BinderVia`], [`ReceiptState`], [`TriggerKind`], [`PushState`] and the plan's
//! `TaskState`. The supervisor refuses a `spawn` of
//! `Program::Unknown` (it never starts a guess); an agent CLI beside Claude starts through
//! `spawn_agent` instead. An agent's name (`SessionInfo::agent`, [`AgentInfo::id`]) is a string,
//! not an enum, so a new agent never fails a message either.
//!
//! These stay strict, so an unknown value still fails its message:
//! - every refusal, which a client must act on as told: [`ResumeRefusal`], [`IsolateRefusal`],
//!   [`BinderRefusal`], [`ProfileRefusal`], [`ReviewRefusal`], [`ComposeRefusal`],
//!   [`PhoneRefusal`], [`ActRefusal`], [`StartRefusal`] (start from phone), [`ServeState`] and
//!   [`ServeFailure`] (the Tailscale check's words), and [`ReceiptReason`] (also
//!   `interrupt_refused`'s reason). Start from phone's options ([`StartOptions`]) are structs whose unknown
//!   fields are ignored; its starts ([`StartSession`], [`ResumeSession`]) refuse any field they don't name;
//! - what a client sends and the supervisor acts on: [`ResumeMode`], [`Role`] (an unknown role is
//!   no hello), [`BasedKind`], [`PushKind`], [`PushLevel`] and [`PushKeySlot`] (a key's channel
//!   and slot are never guessed);
//! - what decides an action: [`RestoreMode`] (what a start restores), [`IsolateRung`] and
//!   [`IsolatePending`] (what an Isolate the user confirms will do, and why it waits), and the
//!   bridge's [`Rule`] (what the phone may do);
//! - what a number is: [`UsageSource`] and [`UsageUnit`] (a level, a ceiling or a pace in a unit
//!   or from a source no one named can't be read, and a client never guesses it);
//! - the phone channel's [`Transport`] and [`PcState`]: only the PWA reads them, with its own
//!   parser;
//! - [`PeekColour`]: carries data; a colour that doesn't parse is a bad screen, not a new kind;
//! - [`ClientMsg`] and [`ServerMsg`] themselves: a client keeps its own copy of the messages it
//!   knows and skips a type it doesn't (see `tests/review_contract.rs`); the supervisor answers an
//!   unknown type with an `error`.
pub mod endpoint;
pub mod frame;
pub mod launcher;
pub mod messages;
pub mod hooks;
pub mod cards;
pub mod missions;
pub mod label;
pub mod paths;
pub mod spy;
pub mod repo;
pub mod review;
pub mod radar;
pub mod peek;
pub mod compose;
pub mod timeline;
pub mod usage;
// The Build Map's plan (the controller plan, M1.5).
pub mod plan;
pub mod actions;
// Project binders (docs/plans/2026-11-27-project-binders.md).
pub mod binders;
// Launch profiles and the key store (docs/plans/2026-11-27-agent-adapters-and-profiles.md, Part B).
pub mod profiles;
// Agent CLIs beside Claude Code (the same plan, §4 and Part C).
pub mod agents;
// A task given to another agent, in its own copy.
pub mod task;
pub mod work;
pub use work::{FEATURE_TALK_DESK, Work};
pub use task::{FEATURE_TASK, MAX_TASK_DIFF, MAX_TASK_FILES, TaskBrought, TaskChanges, TaskCopy, TaskFile, TaskFileKind};
pub use agents::{AgentCaps, AgentInfo, FEATURE_AGENTS, FEATURE_REVIEW_HELPER, FEATURE_SPAWN_FIRST, MAX_REVIEW_ASK, review_ask_ok, spawn_model_ok};
// Shell profiles: a shell tab running cmd, WSL, Git Bash or ssh (approved 2026-11-29).
pub mod shell;
pub use shell::{FEATURE_SHELL_COMMAND, ShellCommand, ShellSource, ShellSpec, ShellSuggestion};
// New project: a folder, its `git init` and its plans, made on the user's click (decided 2026-11-29).
pub mod new_project;
pub use new_project::FEATURE_PROJECT_CREATE;

pub use endpoint::Endpoint;
pub use frame::{decode_output, encode_output};
pub use messages::{
    AGENT_SEEN,
    AgentLink, AgentReport, Brief, ClientMsg, GitBrief, FEATURE_AGENT_LINK, FEATURE_FOCUS, FEATURE_KITTY, LinkState, ResumeMode, ResumeRefusal, FEATURE_PAUSE, FEATURE_PERSIST, FEATURE_SIGNALS, FEATURE_SNAPSHOT, FEATURE_WORKTREE, FEATURE_HOOKS, FEATURE_SPAWN_REQ, FEATURE_SPAWN_KEY, FEATURE_LINKS_TOLD, MAX_SPAWN_KEY, PinRefusal, HookSignal, MAX_LAYOUT_BYTES, Program, Progress, RestoreMode, Restored, SaveTrouble, SavedScreen,
    ServerMsg, SessionId, SessionInfo, TabRecord, WindowPlacement, Worktree,
};
// The Spy (its own block: the Spy plan, Task 4).
pub use spy::{Child, ChildKind, ChildState, FEATURE_SENT_RUNS, FEATURE_SPY, FEATURE_SPY_BATCH, Folded, Job, Lead, PlanCount, SentRun, SpyOf, SpyState, ToolNow};
// The permission mode, shown (the controller plan, M2.9).
pub use spy::{FEATURE_PERMISSION_MODE, PermissionMode};
pub use repo::{Check, CheckState, Checks, Dirty, FEATURE_REPO, MAX_WATCHED_REPOS, RepoOp, RepoState};
// The review (its own block: the review cards plan, Tasks 3 and 5).
pub use review::FEATURE_REVIEW;
// The collision radar (its own block: docs/plans/2026-11-27-collision-radar.md).
pub use radar::{ClearReason, CollisionBy, CollisionFile, CollisionLevel, FEATURE_COLLISIONS, TouchedFile};
// Peek (its own block: the Spy plan, Task 6).
pub use peek::{FEATURE_PEEK, MAX_PEEK_FPS, MAX_PEEKS, PeekColour, PeekRun, PeekScreen, PeekStyle};
// The composer (its own block: the controller plan, M1.1).
pub use compose::{FEATURE_COMPOSE, MAX_COMPOSE_BYTES, MAX_COMPOSE_ID, MAX_RECIPIENTS, ReceiptReason, ReceiptState};
// The timeline (its own block: the review cards plan, §4).
pub use timeline::{FEATURE_TIMELINE, GIT_POINT_FILES, GitFile, GitPoint, MAX_KEEPS_PATH, MAX_TIMELINE_EVENTS, TimelineEvent, TimelineFrame, TimelineGit, TimelineKind};
// The quota forecaster (its own block: docs/plans/2026-11-27-quota-forecaster.md).
pub use usage::{CeilingFrom, CodexUsage, CodexWindow, FEATURE_USAGE, HitWindow, NoForecast, OtherKind, OtherUsage, SessionUsage, StatuslineSnippet, USAGE_SETTINGS, UsageCeiling, UsageExact, UsageForecast, UsageHit, UsageSettings, UsageSource, UsageState, UsageUnit, UsageWarn, UsageWindow};
// The Build Map's plan (its own block: the controller plan, M1.5).
pub use plan::FEATURE_PLAN;
// The controller plan, M2.6-M2.8: the Build Map's timeline, evidence and sources.
pub use plan::{FEATURE_PLAN_FILES, FEATURE_PLAN_HISTORY, FEATURE_PLAN_SOURCE};
// Planning presets for an existing project: the planning files a folder already has.
pub use plan::{FEATURE_PLAN_SURVEY, SurveyFile};
// The collision radar's actions (its own block: docs/plans/2026-11-27-collision-radar.md, Tasks 6-7).
pub use actions::{FEATURE_INTERRUPT, FEATURE_ISOLATE, IsolateFile, IsolatePending, IsolateRefusal, IsolateRung};
// Launch profiles (their own block: the adapters plan, §4).
pub use profiles::{FEATURE_PROFILES, Profile, ProfileRefusal, ProfileTemplate, ProfileVar, ProjectProfile, SecretInfo, SecretText, TabProfile, TemplateConfig, TemplateVar, YOUR_ENVIRONMENT};
// A project's model and effort (the adapters plan, "Decided 2026-11-27": per-project model and effort).
pub mod project_model;
pub use project_model::FEATURE_PROJECT_MODEL;
// Per-agent models through approved subagent files ("Decided 2026-11-28").
pub mod agent_files;
pub use agent_files::FEATURE_AGENT_FILES;
// Project binders (their own block: docs/plans/2026-11-27-project-binders.md, §4).
pub use binders::{BinderInfo, BinderRefusal, BinderRootInfo, BinderVia, FEATURE_BINDERS, MAX_BINDER_ROOTS, MAX_BINDERS, MAX_WORKTREES, MemberWorktree, MembershipEntry, RootRepo, WorktreeEntry, WorktreeRepo};
// Push channels and the trigger feed (their own block: the phone companion plan, Part 1).
pub mod push;
pub use push::{FEATURE_PUSH, FEATURE_TRIGGERS, MAX_PUSH_URL, PushChannel, PushEdit, PushKeySlot, PushKind, PushLast, PushLevel, PushState, TriggerKind};
// The phone companion's supervisor side and its channel (their own block: the phone companion plan,
// §2.9 and §4).
pub mod bridge;
pub use bridge::{
    ActRefusal, BRIDGE_STATE_CLIENT, BasedKind, BasedOn, ComposeRefusal, FEATURE_BRIDGE_ROLE, FEATURE_REMOTE_LINK, MAX_ACT_ID, MAX_REMOTE_LINK, NOT_ALLOWED_FOR_ROLE, PHONE_PROTOCOL, PcState, PhoneMsg, PhoneRefusal, PhoneServerMsg, REFUSED_BY_PC, ReviewRefusal, Role, Rule, Transport,
};
// Kaava Remote: a paired phone sees and drives every tab (its own block: docs/design/phone-remote).
pub mod remote;
pub use remote::{FEATURE_PHONE_PHOTOS, MAX_PHOTO_BYTES, MAX_PHOTOS, MAX_PHOTOS_KEPT, PHOTO_DAYS, FEATURE_PHONE_TASKS, MAX_PHONE_DIFF, MAX_TAB_TASKS, RemoteSame, RemoteStage, RemoteTask, FEATURE_ANSWER_DESK, FEATURE_PHONE_SHELLS, RemoteCommand, RemoteShell, FEATURE_PHONE_STEPS, MAX_STEP_CHANGES, MAX_STEP_OUTPUT, RemoteChange, RemoteStep, FEATURE_PHONE_SCROLL, FEATURE_PHONE_TALK, MAX_SCROLL, MAX_TALK, RemoteTalk, TalkItem, TalkState, FEATURE_PHONE_REMOTE, GuardRow, MAX_ANSWER, MAX_REMOTE_ID, MAX_REMOTE_ITEMS, MAX_REMOTE_STARTS, MAX_REMOTE_TEXT, MAX_VIEW_LINES, MIN_PHONE_SIZE, PHONE_REMOTE_SETTING, PIN_AFTER, PIN_DIGITS, PIN_TRIES, RemoteAct, RemoteAnswer, RemoteDid, RemoteGuard, RemoteInput, RemoteItem, RemoteKey, RemoteKind, RemoteProject, RemoteRefusal, RemoteRow, RemoteState, RemoteTab, RemoteView, RemoteWorkspace, SIZE_GRACE};
// "Build, then critique" and a discussion, begun from a phone.
pub mod duo;
pub use duo::{DUO_KEPT, DuoKind, FEATURE_PHONE_DUO, MAX_DUO_WHY, RemoteDuo};
// Playbooks and their runs (their own block: the controller plan, M2.1-M2.3).
pub mod playbooks;
pub use playbooks::FEATURE_PLAYBOOKS;
// Starting a session from the phone (its own block: the phone companion plan, "Decided 2026-11-27:
// start from phone").
pub mod phone_start;
pub use phone_start::{
    FEATURE_PHONE_START, MAX_PHONE_STARTS, PHONE_START_SETTING, PHONE_START_WINDOW_MS, PhoneDevice, ResumeSession, StartBinder, StartOptions, StartProfile, StartRefusal, StartResumable, StartSession, StartedFrom,
};
// Kaava's own conversation picker (its own block: the resume-ux lane).
pub mod conversations;
pub use conversations::{Conversation, FEATURE_CONVERSATIONS, FEATURE_RESUME_IN_AGENT, MAX_CONVERSATIONS};
// The Windows notification, shown by the supervisor (its own block: the review cards plan, Task 9,
// "Decided 2026-11-28").
pub mod os_notify;
pub use os_notify::{FEATURE_OS_NOTIFY, OS_NOTIFY_SETTING, OsShortcut};
// Pairing a phone, the paired devices, and the supervisor's pipe to the bridge (their own block:
// the phone companion plan, §2.2, Task 6).
pub mod phone_pair;
pub use phone_pair::{BridgeDevice, DeviceInfo, FEATURE_PHONE_PAIR, FromBridge, PairEnd, PairRefusal, SecretB64, Suite, ToBridge};
// The Tailscale transport's read-only check (its own block: the same plan, Task 7).
pub mod phone_push;
pub use phone_push::{DevicePush, FEATURE_PHONE_PUSH, MAX_PUSH_TOOL, PhonePush, PhonePushRefusal, PhonePushState, PushOp, PushPayload, PushSubscription, PushWait, push_host_ok, push_tool_ok};
// The Chief of Staff (its own block: docs/plans/2026-11-28-chief-of-staff-teams.md, §5).
pub mod cos;
pub use cos::{FEATURE_COS, FEATURE_COS_CHANGES, FEATURE_COS_WORKTREE, FEATURE_SMART};
// Change requests and mockups (their own block: docs/plans/2026-11-29-change-requests-and-mockups.md, §5).
pub mod mockups;
pub use mockups::FEATURE_MOCKUPS;
pub mod phone_serve;
pub use phone_serve::{FEATURE_PHONE_SERVE, ServeFailure, ServeState, serve_command, tailnet_host};
// Claude Code's agent teams, read-only, when the user runs them (the controller plan, M3.1).
pub mod agent_teams;
pub use agent_teams::FEATURE_AGENT_TEAMS;
// ACP agents: one adapter for any Agent Client Protocol agent (docs/plans/2026-11-29-acp-adapter.md).
pub mod acp;
pub use acp::FEATURE_ACP;
// Run plan… (the walkthrough): a folder's plan files and its shape, read-only.
pub mod plan_find;
pub use plan_find::FEATURE_PLAN_FIND;
