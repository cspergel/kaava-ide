//! Everything a client needs to reach the Kaava supervisor: wire messages, the
//! output frame codec, the endpoint file, and the supervisor launcher.
pub mod endpoint;
pub mod frame;
pub mod launcher;
pub mod messages;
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
pub use agents::{AgentCaps, AgentInfo, FEATURE_AGENTS};

pub use endpoint::Endpoint;
pub use frame::{decode_output, encode_output};
pub use messages::{
    AgentLink, Brief, ClientMsg, GitBrief, FEATURE_AGENT_LINK, FEATURE_FOCUS, FEATURE_KITTY, LinkState, ResumeMode, ResumeRefusal, FEATURE_PAUSE, FEATURE_PERSIST, FEATURE_SIGNALS, FEATURE_SNAPSHOT, FEATURE_WORKTREE, MAX_LAYOUT_BYTES, Program, Progress, RestoreMode, Restored, SavedScreen,
    ServerMsg, SessionId, SessionInfo, TabRecord, WindowPlacement, Worktree,
};
// The Spy (its own block: the Spy plan, Task 4).
pub use spy::{Child, ChildKind, ChildState, FEATURE_SPY, Folded, Lead, PlanCount, SpyState, ToolNow};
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
pub use usage::{CeilingFrom, FEATURE_USAGE, HitWindow, NoForecast, OtherKind, OtherUsage, SessionUsage, StatuslineSnippet, USAGE_SETTINGS, UsageCeiling, UsageExact, UsageForecast, UsageHit, UsageSettings, UsageSource, UsageState, UsageUnit, UsageWarn, UsageWindow};
// The Build Map's plan (its own block: the controller plan, M1.5).
pub use plan::FEATURE_PLAN;
// The collision radar's actions (its own block: docs/plans/2026-11-27-collision-radar.md, Tasks 6-7).
pub use actions::{FEATURE_INTERRUPT, FEATURE_ISOLATE, IsolateFile, IsolatePending, IsolateRefusal, IsolateRung};
// Launch profiles (their own block: the adapters plan, §4).
pub use profiles::{FEATURE_PROFILES, Profile, ProfileRefusal, ProfileTemplate, ProfileVar, ProjectProfile, SecretInfo, SecretText, TabProfile, TemplateConfig, TemplateVar, YOUR_ENVIRONMENT};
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
// Starting a session from the phone (its own block: the phone companion plan, "Decided 2026-11-27:
// start from phone").
pub mod phone_start;
pub use phone_start::{
    FEATURE_PHONE_START, MAX_PHONE_STARTS, PHONE_START_SETTING, PHONE_START_WINDOW_MS, PhoneDevice, ResumeSession, StartBinder, StartOptions, StartProfile, StartRefusal, StartResumable, StartSession, StartedFrom,
};
