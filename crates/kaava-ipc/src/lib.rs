//! Everything a client needs to reach the Kaava supervisor: wire messages, the
//! output frame codec, the endpoint file, and the supervisor launcher.
pub mod endpoint;
pub mod frame;
pub mod launcher;
pub mod messages;
pub mod paths;
pub mod spy;
pub mod repo;
pub mod compose;

pub use endpoint::Endpoint;
pub use frame::{decode_output, encode_output};
pub use messages::{
    AgentLink, Brief, ClientMsg, GitBrief, FEATURE_AGENT_LINK, FEATURE_FOCUS, FEATURE_KITTY, LinkState, ResumeMode, ResumeRefusal, FEATURE_PAUSE, FEATURE_PERSIST, FEATURE_SIGNALS, FEATURE_SNAPSHOT, FEATURE_WORKTREE, MAX_LAYOUT_BYTES, Program, Progress, RestoreMode, Restored, SavedScreen,
    ServerMsg, SessionId, SessionInfo, TabRecord, WindowPlacement, Worktree,
};
// The Spy (its own block: the Spy plan, Task 4).
pub use spy::{Child, ChildKind, ChildState, FEATURE_SPY, Folded, Lead, PlanCount, SpyState, ToolNow};
pub use repo::{Check, CheckState, Checks, Dirty, FEATURE_REPO, MAX_WATCHED_REPOS, RepoOp, RepoState};
// The composer (its own block: the controller plan, M1.1).
pub use compose::{FEATURE_COMPOSE, MAX_COMPOSE_BYTES, MAX_COMPOSE_ID, MAX_RECIPIENTS, ReceiptReason, ReceiptState};
