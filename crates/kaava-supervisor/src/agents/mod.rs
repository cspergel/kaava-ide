//! What the supervisor knows of the agents its tabs run (Phase 1 plan, Tasks 10 and 11): for
//! Claude Code, which conversation each Claude tab holds, read from Claude's own pid file, and
//! where that conversation's transcript is. Read-only: nothing here ever writes under an agent's
//! folder (gate E14), and a test never reads the user's real one (E10).
//!
//! **The adapter seam** (`docs/plans/2026-11-27-agent-adapters-and-profiles.md`, §2.2, Part A):
//! everything agent-specific sits behind one [`Adapter`] per agent CLI, in a static registry
//! ([`ADAPTERS`]): Claude Code ([`claude::adapter::CLAUDE`]), Codex CLI and Grok. A session no adapter
//! knows (a shell) gets no phase rule, no link, no Spy: the neutral states only (AP4, "honest only"). An adapter is a static: one no live tab uses costs nothing
//! beyond it.
//!
//! [`WorktreeHome`] is the binders' piece of the same seam (the binders plan, PB12).

pub mod claude;
// OpenAI's Codex CLI, the second adapter (the adapters plan, Part C).
pub mod codex;
// xAI's Grok CLI, the third.
pub mod grok;
// The call such an agent runs now, for the agents card and the phone.
pub mod calls;
pub mod cards;
// Any Agent Client Protocol agent, as a Kaava-drawn conversation (docs/plans/2026-11-29-acp-adapter.md).
pub mod acp;
// Claude's RFC 3339 timestamps, and the clock the radar, the usage and the plans read (neutral).
pub mod clock;
// A tab's link to its conversation: the neutral linker (the adapters plan, Task A3).
pub mod link;
// The linker of an agent with no pid file, over its folder of sessions.
pub mod new_sessions;
// An agent typed at a shell's prompt, found by its process.
pub mod typed;
// The neutral records and tailer, and a transcript's tail window (the adapters plan, Task A2).
pub mod record;
pub mod tail;
pub mod step;
pub mod talk;
pub mod transcript;

use std::path::{Path, PathBuf};

use kaava_ipc::Program;

use crate::{environment::EnvVars, signals::Facts};

/// What a session is doing, as its settled signals say by its adapter's recorded rule (the
/// desktop's `classify`, `apps/desktop/src/state/agents.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Working,
    NeedsYou,
    Idle,
}

/// Where an adapter's usage numbers come from (the quota forecaster's; the plan's §2.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageKind {
    /// None read.
    None,
    /// Its plan's limits, as each turn records them in its rollout: Codex's (`usage::codex`).
    CodexLimits,
    /// Tokens from the transcript (est.), and the opt-in status-line samples (exact): Claude's.
    TranscriptAndStatusline,
}

/// The words the Build Map's Start chips ask a lead with (the plan's §2.1, "the lead role").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeadWords {
    /// "use subagents": a CLI whose lead hands its tasks to children.
    Subagents,
    /// "work through the tasks in order and keep the plan current".
    InOrder,
}

/// What an adapter can do (AP4). Every surface asks these, never the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    /// A tab's process is linked to its conversation.
    pub link: bool,
    /// Its transcript is read (the Spy, the brief, the review).
    pub transcript: bool,
    /// Its transcript names children (Claude's subagents).
    pub children: bool,
    /// Its records name the files it edits (the collision radar).
    pub edits: bool,
    /// Its records name its shell calls (the checks).
    pub shell_calls: bool,
    /// A chosen conversation is resumed by its id.
    pub resume: bool,
    /// A conversation is forked by its id.
    pub fork: bool,
    /// Its own flag starts an isolated session (AP12).
    pub isolate: bool,
    /// The composer may type into it (and Interrupt may press its Esc).
    pub composer: bool,
    pub usage: UsageKind,
    pub lead: LeadWords,
}

/// What an adapter starts: the program, resolved (npm shims seen through), and its arguments,
/// which are always none for a new tab (the CLI starts exactly as typed). `warning`: an override
/// that could not be used and was fallen back from, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub warning: Option<String>,
}

/// One agent CLI (the plan's §2.2). Static and cheap: an adapter holds no state.
pub trait Adapter: Send + Sync + 'static {
    /// Its stable name: `claude`.
    fn id(&self) -> &'static str;
    /// How the chrome names it: "Claude Code".
    fn label(&self) -> &'static str;
    /// The wire's program for its tabs (AP14).
    fn program(&self) -> Program;
    fn caps(&self) -> Caps;
    /// The program a new tab starts, from the tab's fresh environment `env`; no arguments.
    fn resolve(&self, env: &EnvVars) -> Result<Launch, String>;
    /// Its own folder for a tab whose environment is `env` (`None`: the supervisor's own),
    /// test-guarded ([`guard_home`]): `None` if there is none to read.
    fn home(&self, env: Option<&EnvVars>) -> Option<PathBuf>;
    /// What the settled signals say by its recorded rule; `None` while they say nothing yet, or
    /// with no rule recorded (never a guess).
    fn phase(&self, facts: &Facts) -> Option<Phase>;
    /// Conversation `conv`'s transcript under its folder `home`, `cwd` its last known folder (a
    /// hint): `None` if there is none (or it keeps none).
    fn transcript(&self, home: &Path, conv: &str, cwd: Option<&str>) -> Option<PathBuf>;
    /// Its transcript's reading for conversation `conv`: lines into neutral events, for a
    /// [`tail::Tail`] (`None`: its transcript is not read).
    fn records(&self, conv: &str) -> Option<Box<dyn tail::RecordParser>>;
    /// A new linker for its tabs (`None`: its tabs are never linked), telling `report` each change
    /// and asking `at_prompt` whether a pending tab sits at its prompt. Made only at its first tab
    /// (the session manager's `LinkHub`).
    fn linker(&self, report: link::Report, at_prompt: link::AtPrompt) -> Option<Box<dyn link::Linker>>;
    /// What the Spy may read of conversation `conv` whose transcript is `transcript` (under
    /// `home`): never more.
    fn watch_set(&self, home: &Path, conv: &str, transcript: &Path) -> WatchSet;
    /// Its arguments to resume conversation `conv` by `mode`, built only in its own `resume.rs`
    /// (P2's guard, `tests/parity_agents.rs`); `None`: not offered. Never a "continue the last
    /// one" form.
    fn resume_args(&self, mode: ResumeMode, conv: &str) -> Option<Vec<String>>;
    /// The checks before conversation `conv` is resumed (a transcript, no second writer, the
    /// folder): where to resume it, or why not.
    fn resume_check(&self, home: &Path, conv: Option<&str>, ctx: &ResumeCtx<'_>) -> Result<ResumeChecked, ResumeRefused>;
    /// Its own flag for an isolated session named `name`, built only in its own `worktree.rs`
    /// (AP12); `None`: it has none, and "New isolated session" is not offered.
    fn isolate_args(&self, name: &str) -> Option<Vec<String>>;
    /// Its arguments for a review ([`kaava_ipc::ClientMsg::SpawnReview`]): it can read the folder and
    /// change nothing, and `ask` is its first message. Built only in its own `review.rs`; `None`: it
    /// cannot be held to reading, and is not asked.
    fn review_args(&self, ask: &str) -> Option<Vec<String>> {
        let _ = ask;
        None
    }
    /// Its arguments for a task in its own copy ([`kaava_ipc::ClientMsg::SpawnTask`]): `ask` its first
    /// message, and nothing else, so its permissions are the user's usual ones. `None`: it takes none.
    fn task_args(&self, ask: &str) -> Option<Vec<String>> {
        let _ = ask;
        None
    }
    /// Its flag for the model a new tab starts on ([`kaava_ipc::ClientMsg::SpawnAgent`]'s `model`, checked):
    /// built only in its own `adapter.rs`. `None`: it has none.
    fn model_args(&self, model: &str) -> Option<Vec<String>> {
        let _ = model;
        None
    }
    /// Its program's file name: what it is looked for by under a shell it was typed in, and what tells
    /// a hook it ran from Claude's (`crate::hook_hub`). `None`: neither.
    fn process(&self) -> Option<&'static str> {
        None
    }
    /// It, running under shell process `(pid, start)` (typed at its prompt), if it does.
    fn running(&self, shell: (u32, u64)) -> Option<typed::Running> {
        typed::running(shell, self.process()?, typed::Which::Newest)
    }
    /// Whether a plain shell's `title` may be its own: for an agent that does not say itself that it runs
    /// ([`kaava_ipc::AgentReport`]). Its process is then looked for: a title alone is never taken for it.
    fn titled(&self, title: &str) -> bool {
        let _ = title;
        false
    }
    /// Which conversation a command typed in a shell goes on with, from its arguments `args`; `None`: a new
    /// one, linked as a new tab's is.
    fn resumes(&self, args: &[String]) -> Option<typed::Resumes> {
        let _ = args;
        None
    }
    /// The model conversation `conv` runs on, for an agent whose transcript does not say (its records' own,
    /// [`record::Batch::model`], come first).
    fn model(&self, home: &Path, conv: &str) -> Option<record::Model> {
        let _ = (home, conv);
        None
    }
    /// How its transcript is read as a conversation ([`talk`], [`step`]); `None`: it is not.
    fn talk(&self) -> Option<talk::Kind> {
        None
    }
}

/// `ask` as an agent's first message on its command line. A single word could be read as one of its
/// subcommands (`resume`, `update`): a space after it makes it none, and says the same.
pub fn first_message(ask: &str) -> String {
    if ask.contains(char::is_whitespace) { ask.to_owned() } else { format!("{ask} ") }
}

/// A new tab's arguments: its `model`, then its first message `text`, last. Why not, in words, when either
/// is not one the agent can be given: then nothing starts.
pub fn first_args(agent: &dyn Adapter, text: Option<&str>, model: Option<&str>) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    if let Some(m) = model {
        if !kaava_ipc::spawn_model_ok(m) {
            return Err("that is not a model's name".into());
        }
        args.extend(agent.model_args(m).ok_or_else(|| format!("{} takes no model when it starts", agent.label()))?);
    }
    if let Some(t) = text {
        if !kaava_ipc::review_ask_ok(t) {
            return Err("the first message is empty, too long, or not plain text".into());
        }
        args.extend(agent.task_args(t).ok_or_else(|| format!("{} takes no first message", agent.label()))?);
    }
    Ok(args)
}

/// What a Resume runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResumeMode {
    /// The conversation itself (Claude: `--resume <id>`).
    Resume,
    /// A new conversation from it, another writer holding it (Claude: `--resume <id>
    /// --fork-session`).
    Fork,
    /// The agent's own picker, the tab not being linked (Claude: `--resume`).
    Choose,
}

/// What a Resume's checks read beyond the agent's folder: the folder the tab's link last named,
/// its start folder, and whether a process (its pid and creation time) is running.
pub struct ResumeCtx<'a> {
    pub link_cwd: Option<&'a str>,
    pub start_cwd: Option<&'a str>,
    pub alive: &'a dyn Fn(u32, u64) -> bool,
    /// The process of a live Kaava tab linked to a conversation, by its id: the writer an agent
    /// with no pid file of its own can be checked against (Codex's).
    pub held: &'a dyn Fn(&str) -> Option<u32>,
}

/// Why a conversation is not resumed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResumeRefused {
    NotLinked,
    NoTranscript,
    /// The process `pid` holds it (alive, its creation time its own).
    Live { pid: u32 },
    /// The folder it would resume in is gone.
    FolderMissing { folder: String },
}

/// A conversation that may be resumed, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeChecked {
    pub id: String,
    pub folder: String,
}

/// What the Spy may read of one conversation (the plan's §2.2, `Adapter::watch_set`): the one
/// folder it watches, with everything under it, and where the conversation's children's own files
/// are, if it has any. Its filter keeps only the conversation's own files in them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchSet {
    /// The folder watched (`None`: nothing to watch).
    pub folder: Option<PathBuf>,
    /// The children's folder, inside `folder` (`None`: no children).
    pub children: Option<PathBuf>,
}

/// Every adapter, in the order they are asked.
pub static ADAPTERS: &[&dyn Adapter] = &[&claude::adapter::CLAUDE, &codex::adapter::CODEX, &grok::adapter::GROK];

/// The adapter named `id`.
pub fn adapter(id: &str) -> Option<&'static dyn Adapter> {
    ADAPTERS.iter().copied().find(|a| a.id() == id)
}

/// The adapter whose tabs run `program`: none for a shell.
pub fn for_program(program: Program) -> Option<&'static dyn Adapter> {
    match program {
        Program::Shell => None,
        p => ADAPTERS.iter().copied().find(|a| a.program() == p),
    }
}

/// The adapter session `info` runs: the agent its `agent` names (a CLI the wire's `program` can't
/// name: AP14), else its program's. None for a shell.
pub fn for_session(info: &kaava_ipc::SessionInfo) -> Option<&'static dyn Adapter> {
    match info.agent.as_deref() {
        Some(id) => adapter(id),
        None => for_program(info.program),
    }
}

/// Every adapter as the wire's `agents` lists it ([`kaava_ipc::ServerMsg::Agents`]): its caps, and
/// whether its program resolves for a new tab in the user's fresh environment now (file checks
/// only: no process is started).
pub fn wire_list() -> Vec<kaava_ipc::AgentInfo> {
    let env = crate::environment::user_environment().ok();
    ADAPTERS
        .iter()
        .map(|a| {
            let c = a.caps();
            kaava_ipc::AgentInfo {
                id: a.id().into(),
                label: a.label().into(),
                caps: kaava_ipc::AgentCaps { link: c.link, transcript: c.transcript, children: c.children, composer: c.composer, isolate: c.isolate, resume: c.resume, fork: c.fork, review: a.review_args("?").is_some(), task: a.task_args("?").is_some() },
                installed: env.as_ref().is_some_and(|e| a.resolve(e).is_ok()),
                kind: None,
                found: None,
            }
        })
        .collect()
}

/// The wire's `agent` for a tab of adapter `a`: its id when its `program` can't say which agent it
/// is (a non-Claude CLI's tab is `shell` to an old client, AP14), else nothing.
pub fn wire_agent(a: &dyn Adapter) -> Option<String> {
    (a.program() == Program::Shell).then(|| a.id().to_owned())
}

/// Session `info`'s phase by its adapter's rule ([`phase`] by its session, so a non-Claude agent's
/// tab gets its own rule, or none).
pub fn phase_of(info: &kaava_ipc::SessionInfo, facts: &Facts) -> Option<Phase> {
    for_session(info).or_else(|| reported(info, facts)).and_then(|a| a.phase(facts))
}

/// The agent a shell tab's program says it is ([`kaava_ipc::AgentReport`]: Codex typed at its
/// prompt): a shell's adapter by the report's `app`, while the report lasts.
pub fn reported(info: &kaava_ipc::SessionInfo, facts: &Facts) -> Option<&'static dyn Adapter> {
    if info.program != Program::Shell || info.agent.is_some() {
        return None;
    }
    let a = adapter(&facts.agent.as_ref()?.app)?;
    (a.program() == Program::Shell).then_some(a)
}

/// What is said for agent `a`, found by its process in a shell whose title is `title`
/// ([`kaava_ipc::AGENT_SEEN`]): its state as its title says it, `unknown` where that says nothing.
pub fn seen_report(a: &dyn Adapter, title: Option<&str>) -> kaava_ipc::AgentReport {
    let facts = Facts { title: title.map(str::to_owned), ..Facts::default() };
    let state = match a.phase(&facts) {
        Some(Phase::Working) => "working",
        Some(Phase::NeedsYou) => "blocked",
        Some(Phase::Idle) => "idle",
        None => "unknown",
    };
    kaava_ipc::AgentReport { app: a.id().into(), state: state.into(), kind: Some(kaava_ipc::AGENT_SEEN.into()) }
}

/// A session's phase by its adapter's rule: `None` for a session no adapter knows (a shell): no
/// rule, so no timeline trigger and never a composer recipient. The plan's Task A1, and Part A's
/// one change of behaviour: a shell whose title starts with a glyph and a space read as Working
/// before (and one with its cursor hidden as Needs you).
pub fn phase(program: Program, facts: &Facts) -> Option<Phase> {
    for_program(program).and_then(|a| a.phase(facts))
}

/// Whether an agent's folder `dir` may be read: anything outside a test; in a test, anything but
/// the user's real one (`real`), however it is spelled, and nothing if `real` cannot be told.
pub fn guard_home(dir: &Path, test_mode: bool, real: Option<&Path>) -> bool {
    if !test_mode {
        return true;
    }
    let Some(real) = real else { return false };
    let norm = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase();
    let (d, r) = (norm(dir), norm(real));
    !(d == r || d.starts_with(&format!("{r}\\")))
}

/// A worktree an agent keeps in a place of its own (the binders plan, PB12): Claude Code's
/// `<repo>\.claude\worktrees\<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// The repository the worktree belongs to (its main checkout's folder).
    pub repo: PathBuf,
    /// The worktree's folder.
    pub top: PathBuf,
    /// Its name (its folder's).
    pub name: String,
}

/// Where an agent keeps its own worktrees: the one agent-specific fact the binders' membership
/// uses (PB3's rule 3, before the worktree's `.git` file exists). Every other fact is the
/// repository's own files.
pub trait WorktreeHome {
    /// The agent's worktree that holds `folder` (absolute), if `folder` is in one, by its path
    /// alone: no file is read.
    fn worktree_home(&self, folder: &Path) -> Option<Home>;

    /// The agent's name, for a worktree it made (the `worktrees` message's `by_agent`).
    fn agent(&self) -> &'static str;
}

/// An agent that keeps no worktrees of its own.
pub struct NoHome;

impl WorktreeHome for NoHome {
    fn worktree_home(&self, _folder: &Path) -> Option<Home> {
        None
    }

    fn agent(&self) -> &'static str {
        "none"
    }
}
