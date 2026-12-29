//! What passes between one phone and the supervisor (the plan's §2.6, §2.9 and §4.2), pure: each
//! call is given one message and says what to send where, so tests drive it without sockets.
//!
//! - **Phone to supervisor.** `hello_phone` first (another major version is told to update, and
//!   the channel closes). A read ([`Rule::Read`]) goes as it is, Peek capped at
//!   [`DEFAULT_PEEK_FPS`] unless the phone asks less, [`kaava_ipc::MAX_PEEK_FPS`] at most, one
//!   session at a time (a second `peek_start` stops the first). An action ([`Rule::Act`]) only
//!   inside `act`, and only when the channel's handshake is complete, the supervisor connection is
//!   live (never queued: refused `not_connected`), the action passes the role's own rules, and
//!   what it was `based_on` is what the bridge knows now (`stale` otherwise). Approve is sent with
//!   `seen_to`, the review's `to_at`, so the supervisor checks the transcript too. Anything else
//!   is refused, and nothing reaches the supervisor.
//! - **Supervisor to phone.** Only §2.9's list ([`forwarded`], an exhaustive match: a new
//!   `ServerMsg` is dropped until it is listed); never an output frame (the bridge never attaches);
//!   `error` reduced to a fixed reason; `state` without the window or the settings. A `signals`
//!   that only turns the title's spinner glyph is dropped (its start and stop still go, so
//!   `status.ts` sees Working). After each forwarded message that changed a session, the session's
//!   revision ([`PhoneServerMsg::Rev`]), which `act`'s `based_on: state` names.
//! - **Web Push** (Task 10): `phone_push` (the role's own, [`Rule::Own`]) only from a channel whose
//!   handshake proved a paired device, rebuilt with that device; its answer goes back as it is.
//! - **Start from phone** (`kaava_ipc::phone_start`): `start_session` only with `based_on:
//!   options`, its `rev` the count of `start_options` forwarded on this channel, and only with ids
//!   from the last of them (a binder, a profile, `isolated` where offered); `resume_session` only
//!   with `based_on: state` on a session that list names resumable. Each is rebuilt from its typed
//!   fields with the channel's own paired device; the phone's never goes on.

use std::collections::HashMap;

use kaava_ipc::{ActRefusal, BasedKind, ClientMsg, NOT_ALLOWED_FOR_ROLE, PHONE_PROTOCOL, PhoneMsg, PhoneRefusal, PhoneServerMsg, REFUSED_BY_PC, Rule, ServerMsg, SessionId, SessionInfo};

/// Peek's rate from the phone unless it asks for less (the plan's §2.5).
pub const DEFAULT_PEEK_FPS: u8 = 2;

/// What to do with one message from the phone.
#[derive(Debug, PartialEq)]
pub enum FromPhone {
    /// Send these to the supervisor, in order.
    Supervisor(Vec<ClientMsg>),
    /// Answer the phone, and send nothing on.
    Phone(String),
    /// `hello_phone` of this version: the caller connects to the supervisor and answers with
    /// [`Relay::welcome`].
    Hello,
    /// Answer the phone, then close the channel.
    Close(String),
}

/// One phone's relay state.
#[derive(Debug, Default)]
pub struct Relay {
    hello: bool,
    /// The supervisor connection is live.
    pub connected: bool,
    /// Each session's revision, and what it was made of.
    revs: HashMap<SessionId, u64>,
    /// The highest revision of a session that has gone: one not known counts on from here, so no old
    /// revision is ever good again.
    rev_floor: u64,
    infos: HashMap<SessionId, SessionInfo>,
    signals: HashMap<SessionId, Signals>,
    /// The session this phone peeks at.
    peeking: Option<SessionId>,
    /// The paired device on this channel ([`crate::channel::Channel::device`]): a start names it.
    pub device: Option<kaava_ipc::PhoneDevice>,
    /// The last `start_options` forwarded, and how many were.
    options: Option<kaava_ipc::StartOptions>,
    options_rev: u64,
}

/// A session's last forwarded `signals`.
#[derive(Debug, Clone, PartialEq)]
struct Signals {
    title: Option<String>,
    cursor_hidden: bool,
    progress: Option<kaava_ipc::Progress>,
    agent: Option<kaava_ipc::AgentReport>,
}

/// The mark Claude Code puts before its title when it is not working (`signals.rs`'s IDLE_MARK).
const IDLE_MARK: char = '\u{2733}';

/// A title's spinner glyph and the text after it (as `signals.rs`'s `spinner`).
fn spinner(title: &str) -> Option<(char, &str)> {
    let mut chars = title.chars();
    let glyph = chars.next()?;
    let text = chars.as_str().strip_prefix(' ')?;
    (!glyph.is_alphanumeric() && !glyph.is_whitespace() && glyph != IDLE_MARK).then_some((glyph, text))
}

/// `next` only turns the spinner glyph of `told`'s title: the same text after another glyph, the
/// same cursor and progress, no bell.
fn glyph_turn_only(told: &Signals, next: &Signals, bell: bool) -> bool {
    let turned = match (told.title.as_deref().and_then(spinner), next.title.as_deref().and_then(spinner)) {
        (Some((a, ta)), Some((b, tb))) => a != b && ta == tb,
        _ => false,
    };
    turned && !bell && told.cursor_hidden == next.cursor_hidden && told.progress == next.progress && told.agent == next.agent
}

/// Whether a supervisor message goes to the phone (§2.9's list). No wildcard: a new variant must
/// be placed here.
pub fn forwarded(m: &ServerMsg) -> bool {
    use ServerMsg as M;
    match m {
        M::Sessions { .. }
        | M::Spawned { .. }
        | M::Exited { .. }
        | M::Signals { .. }
        | M::Activity { .. }
        | M::Link { .. }
        | M::LinksTold
        | M::Spy { .. }
        | M::SpyDetail { .. }
        | M::State { .. }
        | M::Review { .. }
        | M::Reviewed { .. }
        | M::ReviewRefused { .. }
        | M::ReviewMark { .. }
        | M::Collision { .. }
        | M::CollisionCleared { .. }
        | M::TouchedFiles { .. }
        | M::Peek { .. }
        | M::Receipt { .. }
        | M::Usage { .. }
        | M::Interrupted { .. }
        | M::InterruptRefused { .. }
        | M::RemoteLink { .. }
        | M::Trigger { .. }
        // The hook feed (M8): a tab's state, labels only (`watch_hooks` is read).
        | M::Hook { .. }
        // Start from phone (phone_start.rs).
        | M::StartOptions(_)
        | M::PhoneStarted { .. }
        | M::StartRefused { .. }
        // The Build Map's summary (Task 8), reduced (`plan_summary`).
        | M::Plan { .. }
        // Web Push (Task 10): the answer to the phone's own `phone_push`.
        | M::PhonePush(_)
        | M::Error { .. } => true,
        // The hook feed's answers (M8): a result, a whole command, the status, the test: the PC's alone.
        M::AgentReport(_) | M::AskDetail { .. } | M::HooksStatus(_) | M::HooksTest(_) => false,
        // Kaava Remote: the answers to the phone's own typing.
        M::RemoteInputOk { .. } | M::RemoteInputRefused { .. } | M::PhotoKept { .. } | M::View(_) | M::ViewRefused { .. } | M::Sized { .. } | M::SizeRefused { .. } | M::PcUse { .. } => true,
        M::Workspace(_) | M::TabState { .. } | M::LastAnswer { .. } | M::Talk { .. } | M::TalkStep { .. } | M::ShellCommands { .. } | M::RemoteStarted { .. } | M::RemoteStartRefused { .. } | M::RemoteClosed { .. } | M::RemoteUnlocked { .. } | M::RemoteLocked { .. } | M::RemotePinRefused { .. } | M::RemoteOff => true,
        // The answers about a tab's tasks (never the folder of a copy).
        M::TaskSeen { .. } | M::TaskGiven { .. } | M::DuoStarted { .. } => true,
        // Never asked for by a phone (`sent_talk` is refused).
        M::SentTalk { .. } => false,
        // For the desktop to open, begin or stop.
        M::TaskAsked { .. } | M::DuoAsked { .. } | M::DuoStopAsked { .. } => false,
        // Who is connected: the desktop's to show.
        M::Card(_) | M::RemotePhones { .. } | M::RemoteLog { .. } | M::RemoteDid(_) => false,
        // Missions, asked for with `watch_missions`: only while Kaava Remote is on.
        M::Mission(_) | M::MissionGone { .. } => true,
        // An `answer` only ever answers the PC's own `request` (the bridge never sends one).
        M::Answer { .. } => false,
        // The welcome is the bridge's own (`welcome_phone`); the rest is the PC's alone.
        M::Welcome { .. }
        | M::Attached { .. }
        | M::Kitty { .. }
        | M::Flushed
        | M::Cleared { .. }
        | M::ResumeReady { .. }
        | M::ResumeRefused { .. }
        | M::Brief { .. }
        | M::Resumed { .. }
        | M::WorktreeIgnore { .. }
        | M::TaskStarted { .. }
        | M::TaskLooked { .. }
        | M::Work { .. }
        | M::TaskIgnored { .. }
        | M::TaskBrought { .. }
        | M::Saving { .. }
        | M::TaskRemoved { .. }
        // The Spy's batched states (SM1): the page's alone (the bridge watches as `watch_spy`).
        | M::Spies { .. }
        | M::Repo { .. }
        | M::Timeline { .. }
        | M::TimelineEvent { .. }
        | M::TimelineAt { .. }
        | M::StatuslineSnippet { .. }
        | M::PlanVersion { .. }
        | M::PlanHistory { .. }
        | M::PlanTaskFiles { .. }
        | M::PlanSurvey { .. }
        // The Chief of Staff (its plan, §5): the PC's alone; the relay forwards none of it.
        | M::Cos { .. }
        | M::QuestionsReply { .. }
        // Smart mode's drill-down (Part S): the PC's alone.
        | M::SpawnFacts { .. }
        // Agent teams (the controller plan, M3.1): a read of the PC's Claude folder, its alone.
        | M::AgentTeams { .. }
        // Change requests and mockups (their plan, §5): the PC's alone; the relay forwards none.
        | M::InboxStaged { .. }
        | M::InboxState { .. }
        | M::Image { .. }
        | M::Captured { .. }
        // New project's replies (FEATURE_PROJECT_CREATE): the PC's alone, as the request is.
        | M::ProjectCreated { .. }
        | M::ProjectCreateRefused { .. }
        // Run plan…'s read (FEATURE_PLAN_FIND): the PC's alone, as the request is.
        | M::PlanFound { .. }
        | M::IsolatePlan { .. }
        | M::IsolateRefused { .. }
        | M::Isolated { .. }
        | M::IsolatePending { .. }
        | M::TimelineKeeps { .. }
        | M::Binders { .. }
        | M::Membership { .. }
        | M::BinderSaved { .. }
        | M::BinderRefused { .. }
        | M::BinderState { .. }
        | M::BinderClosed { .. }
        | M::BinderForgotten { .. }
        | M::Worktrees { .. }
        | M::Profiles { .. }
        | M::ProfileSaved { .. }
        | M::ProfileRefused { .. }
        | M::SecretSaved { .. }
        | M::ProfileTemplates { .. }
        | M::ProfileFolderMade { .. }
        // Shell profiles' suggestions: the PC's Windows Terminal settings, never forwarded.
        | M::ShellSuggestions { .. }
        // A project's model and effort, and the approved settings write: the PC's alone.
        | M::ProjectModels { .. }
        | M::ProjectModelRefused { .. }
        | M::ClaudeSettingPreview { .. }
        | M::ClaudeSettingWritten { .. }
        // Per-agent subagent files: the PC's alone.
        | M::AgentFiles { .. }
        | M::AgentFilesPreview { .. }
        | M::AgentFilesRefused { .. }
        // The Windows notification's shortcut and a toast's click: the PC's alone.
        | M::OsNotify { .. }
        | M::NotifyOpen { .. }
        | M::Agents { .. }
        | M::PushChannels { .. }
        | M::PushRefused { .. }
        // Playbooks and their runs (the controller plan, M2.2): the PC's alone for now.
        | M::Playbooks { .. }
        | M::PlaybookRefused { .. }
        | M::RunPlan { .. }
        | M::Run { .. }
        | M::RunEnded { .. }
        | M::RunRefused { .. }
        // Kaava's conversation picker: its prompts never reach the phone.
        | M::Conversations { .. }
        // Studio's Describe reader (M2.5): the PC's alone.
        | M::PlaybookReply { .. }
        // Team Builder's Describe reader: the PC's alone.
        | M::TeamReply { .. }
        // Pairing and the device list (Task 6): the desktop's alone, and never asked for by the
        // role; a pairing secret never reaches a phone this way.
        | M::PhoneDevices { .. }
        | M::PairOffer { .. }
        | M::PairPending { .. }
        | M::PairEnded { .. }
        | M::PairRefused { .. }
        // The Tailscale check (Task 7): the desktop's alone.
        | M::PhoneServe { .. }
        // ACP agents (the ACP plan, §4): none forwarded until the plan's Task X8.
        | M::AcpSessions { .. }
        | M::AcpSession { .. }
        | M::AcpRefused { .. }
        | M::AcpEvents { .. }
        | M::AcpReceipt { .. }
        | M::AcpAnswered { .. }
        | M::AcpAnswerRefused { .. }
        | M::AcpActRefused { .. }
        | M::AcpConversations { .. } => false,
    }
}

/// The features the phone is told of: the supervisor's that the bridge forwards something of.
pub const PHONE_FEATURES: &[&str] = &[
    kaava_ipc::FEATURE_PHONE_REMOTE,
    kaava_ipc::FEATURE_PHONE_TALK,
    kaava_ipc::FEATURE_PHONE_SCROLL,
    kaava_ipc::FEATURE_PHONE_STEPS,
    kaava_ipc::FEATURE_PHONE_SHELLS,
    kaava_ipc::FEATURE_PHONE_TASKS,
    kaava_ipc::FEATURE_PHONE_DUO,
    kaava_ipc::FEATURE_PHONE_PHOTOS,
    "signals",
    "persist",
    "agent_link",
    "spy",
    "review",
    "collisions",
    "peek",
    "compose",
    "interrupt",
    "usage",
    "triggers",
    kaava_ipc::FEATURE_BRIDGE_ROLE,
    kaava_ipc::FEATURE_REMOTE_LINK,
    kaava_ipc::FEATURE_PHONE_START,
    kaava_ipc::FEATURE_PLAN,
    kaava_ipc::FEATURE_PHONE_PUSH,
];

/// A folder as Windows compares paths (the supervisor's `plan_watch::key_of`).
fn folder_key(folder: &str) -> String {
    let mut k = folder.trim().replace('/', "\\").to_lowercase();
    while k.len() > 3 && k.ends_with('\\') {
        k.pop();
    }
    k
}

/// What the phone is told of an unreadable plan file: a fixed reason, never the parser's words.
pub const PLAN_UNREADABLE: &str = "the plan file can't be read now";

/// The Build Map's summary (Task 8): the plan's title, phases and tasks (each its id, phase, name,
/// state and owner), and when it was seen. Nothing of its history, commits, source, file, a task's
/// notes or its dependencies, and an error only as [`PLAN_UNREADABLE`] with its line.
fn plan_summary(m: ServerMsg) -> ServerMsg {
    use kaava_ipc::plan::{BuildPlan, PlanError, PlanPhase, PlanTask};
    let ServerMsg::Plan { path, plan, error, seen_at, .. } = m else { return m };
    let plan = plan.map(|p| {
        let BuildPlan { title, phases, tasks, dropped, .. } = *p;
        // By name, never `..t`: a field a newer plan adds (v2's tickets, branches, areas) stays off
        // the phone until it is listed here.
        Box::new(BuildPlan {
            title,
            phases: phases.into_iter().map(|ph| PlanPhase { id: ph.id, name: ph.name, ..PlanPhase::default() }).collect(),
            tasks: tasks.into_iter().map(|t| PlanTask { owner: t.owner, ..PlanTask::new(t.id, t.phase, t.name, t.state) }).collect(),
            dropped,
            ..BuildPlan::default()
        })
    });
    let error = error.map(|e| PlanError { line: e.line, message: PLAN_UNREADABLE.into() });
    ServerMsg::Plan { path, file: None, plan, error, seen_at, versions: Vec::new(), commits: Vec::new(), source: None, changed: Vec::new(), frontier: None }
}

fn json<T: serde::Serialize>(m: &T) -> String {
    serde_json::to_string(m).expect("messages serialize")
}

fn act_refused(id: &str, reason: ActRefusal) -> FromPhone {
    FromPhone::Phone(json(&PhoneServerMsg::ActRefused { id: id.into(), reason }))
}

fn not_allowed() -> FromPhone {
    FromPhone::Phone(json(&ServerMsg::Error { message: NOT_ALLOWED_FOR_ROLE.into() }))
}

impl Relay {
    /// The answer to `hello_phone` once the supervisor's `welcome` (`features`) came, or with
    /// none (the supervisor isn't reachable: every action is refused `not_connected`).
    pub fn welcome(&self, pc_name: &str, transport: kaava_ipc::Transport, features: Option<&[String]>) -> String {
        let features = features.map(|f| f.iter().filter(|x| PHONE_FEATURES.contains(&x.as_str())).cloned().collect()).unwrap_or_default();
        json(&PhoneServerMsg::WelcomePhone { v: PHONE_PROTOCOL, pc_name: pc_name.into(), features, transport, pc: kaava_ipc::PcState::Awake })
    }

    /// Whether `path` is (as Windows compares paths) the folder of a session forwarded to this phone.
    fn session_folder(&self, path: &str) -> bool {
        let key = folder_key(path);
        !key.is_empty() && self.infos.values().any(|s| s.cwd.as_deref().is_some_and(|c| folder_key(c) == key))
    }

    /// Session `id`'s revision now.
    pub fn rev(&self, id: SessionId) -> u64 {
        self.revs.get(&id).copied().unwrap_or(0)
    }

    /// One message from the phone; `ready`: the channel's handshake is complete.
    pub fn from_phone(&mut self, text: &str, ready: bool) -> FromPhone {
        if let Ok(m) = serde_json::from_str::<PhoneMsg>(text) {
            return match m {
                PhoneMsg::HelloPhone { v, .. } if v == PHONE_PROTOCOL => {
                    self.hello = true;
                    FromPhone::Hello
                }
                PhoneMsg::HelloPhone { v, .. } => {
                    let reason = if v > PHONE_PROTOCOL { PhoneRefusal::UpdatePc } else { PhoneRefusal::ReloadApp };
                    FromPhone::Close(json(&PhoneServerMsg::PhoneRefused { reason }))
                }
                PhoneMsg::Ping => FromPhone::Phone(json(&PhoneServerMsg::Pong)),
                _ if !self.hello => FromPhone::Close(json(&ServerMsg::Error { message: "hello_phone first".into() })),
                PhoneMsg::Act { id, based_on, msg } => self.act(&id, based_on, msg, ready),
            };
        }
        let Ok(msg) = serde_json::from_str::<ClientMsg>(text) else {
            return FromPhone::Phone(json(&ServerMsg::Error { message: REFUSED_BY_PC.into() }));
        };
        if !self.hello {
            return FromPhone::Close(json(&ServerMsg::Error { message: "hello_phone first".into() }));
        }
        // Web Push (Task 10): the phone's own subscription, only from a channel whose handshake
        // proved a paired device, rebuilt with that device (the phone's word for it never goes on).
        if let ClientMsg::PhonePush(p) = msg {
            let Some(device) = self.device.clone().filter(|_| ready) else { return not_allowed() };
            if !self.connected {
                return FromPhone::Phone(json(&ServerMsg::Error { message: REFUSED_BY_PC.into() }));
            }
            return FromPhone::Supervisor(vec![ClientMsg::PhonePush(kaava_ipc::PhonePush { device: Some(device), ..p })]);
        }
        // Kaava Remote: only from a channel whose handshake proved a paired device.
        let drives = kaava_ipc::bridge::rule(&msg) == Rule::Drive && ready && self.device.is_some();
        if kaava_ipc::bridge::rule(&msg) != Rule::Read && !drives {
            // Refused, or an action sent outside `act`.
            return not_allowed();
        }
        if !self.connected {
            return FromPhone::Phone(json(&ServerMsg::Error { message: REFUSED_BY_PC.into() }));
        }
        match msg {
            ClientMsg::PeekStart { session_id, fps } => {
                let fps = if fps == 0 { DEFAULT_PEEK_FPS } else { fps.min(kaava_ipc::MAX_PEEK_FPS) };
                let mut out = Vec::new();
                if let Some(old) = self.peeking.replace(session_id).filter(|o| *o != session_id) {
                    out.push(ClientMsg::PeekStop { session_id: old });
                }
                out.push(ClientMsg::PeekStart { session_id, fps });
                FromPhone::Supervisor(out)
            }
            ClientMsg::PeekStop { session_id } => {
                if self.peeking == Some(session_id) {
                    self.peeking = None;
                }
                FromPhone::Supervisor(vec![ClientMsg::PeekStop { session_id }])
            }
            ClientMsg::LoadState { .. } => FromPhone::Supervisor(vec![ClientMsg::LoadState { client: kaava_ipc::BRIDGE_STATE_CLIENT.into() }]),
            // The Build Map's summary: only a folder one of the sessions forwarded works in.
            ClientMsg::WatchPlan { path } if !self.session_folder(&path) => not_allowed(),
            m => FromPhone::Supervisor(vec![m]),
        }
    }

    fn act(&mut self, id: &str, based_on: kaava_ipc::BasedOn, msg: ClientMsg, ready: bool) -> FromPhone {
        let id_ok = !id.is_empty() && id.len() <= kaava_ipc::MAX_ACT_ID && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        if !id_ok || !ready || kaava_ipc::bridge::rule(&msg) != Rule::Act {
            return act_refused(if id_ok { id } else { "" }, ActRefusal::NotAllowed);
        }
        if !self.connected {
            return act_refused(id, ActRefusal::NotConnected);
        }
        // Start from phone: the ids from the PC's own last list, the device the channel's.
        match (msg, based_on.kind) {
            (ClientMsg::StartSession(s), BasedKind::Options) => self.start(id, based_on.rev, s),
            (ClientMsg::ResumeSession(r), BasedKind::State) => self.resume(id, based_on.rev, r),
            (ClientMsg::StartSession(_) | ClientMsg::ResumeSession(_), _) | (_, BasedKind::Options) => act_refused(id, ActRefusal::NotAllowed),
            (m, _) => self.act_on(id, based_on, m),
        }
    }

    /// The five actions of §2.6, `based_on` checked.
    fn act_on(&mut self, id: &str, based_on: kaava_ipc::BasedOn, msg: ClientMsg) -> FromPhone {
        let target = match (&msg, based_on.kind) {
            (ClientMsg::ReviewApprove { session_id, .. }, BasedKind::Review) => {
                return FromPhone::Supervisor(vec![ClientMsg::ReviewApprove { session_id: *session_id, seen_to: Some(based_on.rev) }]);
            }
            (ClientMsg::ReviewApprove { .. }, BasedKind::State) | (_, BasedKind::Review) => return act_refused(id, ActRefusal::NotAllowed),
            (ClientMsg::Interrupt { session_id } | ClientMsg::SetHold { session_id, .. } | ClientMsg::CancelHeld { session_id, .. }, BasedKind::State) => *session_id,
            (ClientMsg::Compose { to, text, hold, .. }, BasedKind::State) => {
                if kaava_ipc::bridge::bridge_compose(to, text, *hold).is_err() {
                    return act_refused(id, ActRefusal::NotAllowed);
                }
                to[0]
            }
            _ => return act_refused(id, ActRefusal::NotAllowed),
        };
        if based_on.rev != self.rev(target) {
            return act_refused(id, ActRefusal::Stale);
        }
        FromPhone::Supervisor(vec![msg])
    }

    /// `start_session`: on the last options, and only with what they offered.
    fn start(&mut self, id: &str, rev: u64, s: kaava_ipc::StartSession) -> FromPhone {
        let Some(device) = self.device.clone() else { return act_refused(id, ActRefusal::NotAllowed) };
        if rev != self.options_rev {
            return act_refused(id, ActRefusal::Stale);
        }
        let Some(opts) = self.options.as_ref().filter(|o| o.on) else { return act_refused(id, ActRefusal::NotAllowed) };
        let Some(binder) = opts.binders.iter().find(|b| b.id == s.binder_id) else { return act_refused(id, ActRefusal::Stale) };
        let profile_ok = s.profile_id.as_deref().is_none_or(|p| p == kaava_ipc::YOUR_ENVIRONMENT || opts.profiles.iter().any(|x| x.id == p));
        if !profile_ok {
            return act_refused(id, ActRefusal::Stale);
        }
        if s.isolated && !binder.isolate {
            return act_refused(id, ActRefusal::NotAllowed);
        }
        FromPhone::Supervisor(vec![ClientMsg::StartSession(kaava_ipc::StartSession { binder_id: binder.id.clone(), profile_id: s.profile_id, isolated: s.isolated, device: Some(device) })])
    }

    /// `resume_session`: on the session's state now, and only one the last options named.
    fn resume(&mut self, id: &str, rev: u64, r: kaava_ipc::ResumeSession) -> FromPhone {
        let Some(device) = self.device.clone() else { return act_refused(id, ActRefusal::NotAllowed) };
        let Some(opts) = self.options.as_ref().filter(|o| o.on) else { return act_refused(id, ActRefusal::NotAllowed) };
        if rev != self.rev(r.session_id) || !opts.resumable.iter().any(|x| x.session_id == r.session_id) {
            return act_refused(id, ActRefusal::Stale);
        }
        FromPhone::Supervisor(vec![ClientMsg::ResumeSession(kaava_ipc::ResumeSession { session_id: r.session_id, device: Some(device) })])
    }

    /// One message from the supervisor: what goes to the phone, in order.
    pub fn from_supervisor(&mut self, m: ServerMsg) -> Vec<String> {
        if !forwarded(&m) {
            return Vec::new();
        }
        let mut changed: Vec<SessionId> = Vec::new();
        let m = match m {
            ServerMsg::Error { message } => {
                let kept = message == NOT_ALLOWED_FOR_ROLE || message.starts_with(&format!("{NOT_ALLOWED_FOR_ROLE}: "));
                ServerMsg::Error { message: if kept { message } else { REFUSED_BY_PC.into() } }
            }
            ServerMsg::State { restore_mode, retention_days, tabs, layout, .. } => ServerMsg::State { restore_mode, retention_days, window: None, tabs, layout, settings: Default::default() },
            ServerMsg::Signals { session_id, title, cursor_hidden, progress, agent, bell } => {
                let next = Signals { title: title.clone(), cursor_hidden, progress, agent: agent.clone() };
                // The glyph's turn alone (or nothing new) is dropped, and is what the phone's title is
                // compared with next: Working starting or stopping still goes.
                let told = self.signals.insert(session_id, next.clone());
                if told.is_some_and(|told| !bell && (told == next || glyph_turn_only(&told, &next, bell))) {
                    return Vec::new();
                }
                changed.push(session_id);
                ServerMsg::Signals { session_id, title, cursor_hidden, progress, agent, bell }
            }
            ServerMsg::Sessions { sessions } => {
                for s in &sessions {
                    if self.infos.get(&s.session_id) != Some(s) {
                        self.infos.insert(s.session_id, s.clone());
                        changed.push(s.session_id);
                    }
                }
                let ids: Vec<SessionId> = sessions.iter().map(|s| s.session_id).collect();
                self.infos.retain(|id, _| ids.contains(id));
                self.signals.retain(|id, _| ids.contains(id));
                let floor = self.revs.iter().filter(|(id, _)| !ids.contains(id)).map(|(_, rev)| *rev).max();
                self.rev_floor = self.rev_floor.max(floor.unwrap_or(0));
                self.revs.retain(|id, _| ids.contains(id));
                ServerMsg::Sessions { sessions }
            }
            ServerMsg::Spawned { session } => {
                changed.push(session.session_id);
                self.infos.insert(session.session_id, session.clone());
                ServerMsg::Spawned { session }
            }
            // Start from phone: the options a start must be based on; a started tab, as `spawned`.
            ServerMsg::StartOptions(o) => {
                self.options_rev += 1;
                self.options = Some(o.clone());
                ServerMsg::StartOptions(o)
            }
            ServerMsg::PhoneStarted { session, from } => {
                changed.push(session.session_id);
                self.infos.insert(session.session_id, session.clone());
                ServerMsg::PhoneStarted { session, from }
            }
            m @ ServerMsg::Plan { .. } => plan_summary(m),
            ServerMsg::Exited { session_id, exit_code, killed } => {
                changed.push(session_id);
                if let Some(i) = self.infos.get_mut(&session_id) {
                    i.alive = false;
                }
                ServerMsg::Exited { session_id, exit_code, killed }
            }
            m => m,
        };
        let mut out = vec![json(&m)];
        for id in changed {
            let rev = self.revs.entry(id).or_insert(self.rev_floor);
            *rev += 1;
            out.push(json(&PhoneServerMsg::Rev { session_id: id, rev: *rev }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use kaava_ipc::{BasedOn, Program};

    use super::*;

    fn relay() -> Relay {
        let mut r = Relay { connected: true, ..Relay::default() };
        assert_eq!(r.from_phone(r#"{"type":"hello_phone","v":1,"app_version":"0.0.1"}"#, true), FromPhone::Hello);
        r
    }

    fn sig(id: SessionId, title: &str) -> ServerMsg {
        ServerMsg::Signals { session_id: id, title: Some(title.into()), cursor_hidden: false, progress: None, agent: None, bell: false }
    }

    fn act(id: &str, kind: BasedKind, rev: u64, msg: ClientMsg) -> String {
        json(&PhoneMsg::Act { id: id.into(), based_on: BasedOn { kind, rev }, msg })
    }

    fn info(id: SessionId) -> SessionInfo {
        SessionInfo { session_id: id, title: "S02 · Claude Code".into(), program: Program::Claude, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None }
    }

    #[test]
    fn another_major_version_is_told_to_update_and_nothing_before_hello_goes_on() {
        let mut r = Relay { connected: true, ..Relay::default() };
        assert!(matches!(r.from_phone(r#"{"type":"list"}"#, true), FromPhone::Close(_)));
        assert_eq!(r.from_phone(r#"{"type":"hello_phone","v":2,"app_version":"9"}"#, true), FromPhone::Close(r#"{"type":"phone_refused","reason":"update_pc"}"#.into()));
        assert_eq!(r.from_phone(r#"{"type":"hello_phone","v":0,"app_version":"0"}"#, true), FromPhone::Close(r#"{"type":"phone_refused","reason":"reload_app"}"#.into()));
        assert_eq!(r.from_phone(r#"{"type":"ping"}"#, true), FromPhone::Phone(r#"{"type":"pong"}"#.into()));
    }

    #[test]
    fn reads_go_on_actions_only_inside_act_and_the_rest_never() {
        let mut r = relay();
        assert_eq!(r.from_phone(r#"{"type":"list"}"#, true), FromPhone::Supervisor(vec![ClientMsg::List]));
        assert_eq!(r.from_phone(r#"{"type":"load_state","client":"other"}"#, true), FromPhone::Supervisor(vec![ClientMsg::LoadState { client: "desktop".into() }]));
        for refused in [r#"{"type":"input","session_id":2,"data":"x"}"#, r#"{"type":"attach","session_id":2}"#, r#"{"type":"interrupt","session_id":2}"#, r#"{"type":"send_held","id":"m","session_id":2}"#] {
            assert_eq!(r.from_phone(refused, true), not_allowed(), "{refused}");
        }
        assert_eq!(r.from_phone(&act("a1", BasedKind::State, 0, ClientMsg::Input { session_id: 2, data: "x".into() }), true), act_refused("a1", ActRefusal::NotAllowed));
    }

    /// A shell profile's command (kaava_ipc::shell): never from the phone, as a plain message or
    /// inside `act`, and its suggestions (the PC's Windows Terminal settings) neither.
    #[test]
    fn a_spawn_with_a_command_never_goes_on_from_the_phone() {
        let mut r = relay();
        let spawn = ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: Some(Box::new(kaava_ipc::ShellCommand { exe: "cmd.exe".into(), args: vec!["/c".into(), "echo hi".into()] })) };
        assert_eq!(r.from_phone(&json(&spawn), true), not_allowed());
        assert_eq!(r.from_phone(&act("a9", BasedKind::State, 0, spawn), true), act_refused("a9", ActRefusal::NotAllowed));
        assert_eq!(r.from_phone(r#"{"type":"shell_suggestions"}"#, true), not_allowed());
    }

    /// A result card is the desktop's alone: an agent's it sent out, and a tab's own turn (`agent` empty);
    /// nor can a phone ask for them.
    #[test]
    fn no_result_card_goes_on_to_a_phone() {
        for agent in ["a1", ""] {
            assert!(!forwarded(&ServerMsg::Card(Box::new(kaava_ipc::cards::ResultCard { session_id: 3, agent: agent.into(), ..Default::default() }))), "{agent:?}");
        }
        assert_eq!(relay().from_phone(r#"{"type":"watch_cards"}"#, true), not_allowed());
        assert!(!PHONE_FEATURES.iter().any(|f| [kaava_ipc::cards::FEATURE_CARDS, kaava_ipc::cards::FEATURE_TURN_CARDS].contains(f)));
    }

    /// New project (docs/plans/2026-11-29-new-project.md): a folder and `git init` on the PC are
    /// never asked for from the phone, and neither reply goes on to it.
    #[test]
    fn project_create_never_goes_on_from_the_phone() {
        let mut r = relay();
        assert_eq!(r.from_phone(r#"{"type":"project_create","parent":"C:\\Work","name":"x","init_git":true}"#, true), not_allowed());
        assert!(!forwarded(&ServerMsg::ProjectCreated { path: r"C:\Work\x".into(), git: true, binder_id: None, files: vec![] }));
        assert!(!forwarded(&ServerMsg::ProjectCreateRefused { reason: kaava_ipc::new_project::CreateRefusal::Exists, path: None, detail: None }));
    }

    /// Run plan… (the walkthrough): the phone never reads a PC folder's plan files, and the reply
    /// never goes on to it.
    #[test]
    fn plan_find_never_goes_on_from_the_phone() {
        let mut r = relay();
        assert_eq!(r.from_phone(r#"{"type":"plan_find","path":"C:\\Work\\App"}"#, true), not_allowed());
        assert!(!forwarded(&ServerMsg::PlanFound { path: r"C:\Work\App".into(), files: vec![], more: 0, repo: kaava_ipc::plan_find::RepoShape::default() }));
    }

    #[test]
    fn an_action_needs_the_handshake_a_live_supervisor_and_fresh_state_and_is_never_queued() {
        let mut r = relay();
        let interrupt = |rev| act("a2", BasedKind::State, rev, ClientMsg::Interrupt { session_id: 2 });
        assert_eq!(r.from_phone(&interrupt(0), false), act_refused("a2", ActRefusal::NotAllowed), "before the handshake");
        assert_eq!(r.from_phone(&interrupt(0), true), FromPhone::Supervisor(vec![ClientMsg::Interrupt { session_id: 2 }]));
        // The session moved on: its rev is 1 now, and the phone's 0 is stale.
        assert_eq!(r.from_supervisor(sig(2, "✳ done")), [json(&sig(2, "✳ done")), json(&PhoneServerMsg::Rev { session_id: 2, rev: 1 })]);
        assert_eq!(r.from_phone(&interrupt(0), true), act_refused("a2", ActRefusal::Stale));
        assert_eq!(r.from_phone(&interrupt(2), true), act_refused("a2", ActRefusal::Stale), "a rev from the future");
        assert_eq!(r.from_phone(&interrupt(1), true), FromPhone::Supervisor(vec![ClientMsg::Interrupt { session_id: 2 }]));
        r.connected = false;
        assert_eq!(r.from_phone(&interrupt(1), true), act_refused("a2", ActRefusal::NotConnected), "never queued");
        r.connected = true;
        assert_eq!(r.from_phone(&interrupt(1), true), FromPhone::Supervisor(vec![ClientMsg::Interrupt { session_id: 2 }]), "only what was sent after the reconnect");
    }

    #[test]
    fn approve_carries_the_reviews_time_as_seen_to_and_compose_keeps_the_roles_rules() {
        let mut r = relay();
        let approve = |kind| act("a1", kind, 1_764_166_800_000, ClientMsg::ReviewApprove { session_id: 2, seen_to: None });
        assert_eq!(r.from_phone(&approve(BasedKind::Review), true), FromPhone::Supervisor(vec![ClientMsg::ReviewApprove { session_id: 2, seen_to: Some(1_764_166_800_000) }]));
        assert_eq!(r.from_phone(&approve(BasedKind::State), true), act_refused("a1", ActRefusal::NotAllowed));
        let compose = |to: Vec<SessionId>, text: &str, hold| act("a5", BasedKind::State, 0, ClientMsg::Compose { id: "phone-a5".into(), to, text: text.into(), hold });
        assert!(matches!(r.from_phone(&compose(vec![2], "run the tests", true), true), FromPhone::Supervisor(_)));
        for bad in [compose(vec![2], "run", false), compose(vec![2, 3], "run", true), compose(vec![2], "/clear", true), compose(vec![], "run", true)] {
            assert_eq!(r.from_phone(&bad, true), act_refused("a5", ActRefusal::NotAllowed), "{bad}");
        }
        assert_eq!(r.from_phone(&act("bad id!", BasedKind::State, 0, ClientMsg::Interrupt { session_id: 2 }), true), act_refused("", ActRefusal::NotAllowed));
    }

    #[test]
    fn the_spinners_turn_is_dropped_but_its_start_and_stop_are_sent() {
        let mut r = relay();
        assert_eq!(r.from_supervisor(sig(2, "◐ Fixing lint")).len(), 2, "Working starts: sent, with its rev");
        assert!(r.from_supervisor(sig(2, "◑ Fixing lint")).is_empty(), "the glyph's turn alone");
        assert!(r.from_supervisor(sig(2, "◐ Fixing lint")).is_empty());
        assert_eq!(r.from_supervisor(sig(2, "◐ Fixing tests")).len(), 2, "a new text");
        let bell = ServerMsg::Signals { session_id: 2, title: Some("◑ Fixing tests".into()), cursor_hidden: false, progress: None, agent: None, bell: true };
        assert_eq!(r.from_supervisor(bell).len(), 2, "a bell");
        assert_eq!(r.from_supervisor(sig(2, "✳ Fixing tests")).len(), 2, "Working stops: sent");
        assert_eq!(r.from_supervisor(sig(3, "◑ Other")).len(), 2, "per session");
    }

    #[test]
    fn only_the_plans_messages_reach_the_phone_and_errors_say_a_fixed_reason() {
        let mut r = relay();
        assert!(r.from_supervisor(ServerMsg::Welcome { supervisor_version: "0".into(), features: vec![] }).is_empty());
        // Kaava Remote's page asks for this one before anything else.
        assert!(r.welcome("Desk", kaava_ipc::Transport::Tailscale, Some(&["phone_remote".into(), "attach_only".into()])).contains(r#""features":["phone_remote"]"#));
        assert!(r.from_supervisor(ServerMsg::Kitty { session_id: 2, flags: 1 }).is_empty());
        assert!(r.from_supervisor(ServerMsg::Flushed).is_empty());
        assert!(r.from_supervisor(ServerMsg::PushRefused { kind: kaava_ipc::PushKind::Ntfy, message: "x".into() }).is_empty());
        assert_eq!(r.from_supervisor(ServerMsg::Error { message: r"open C:\Users\me\secret.txt: denied".into() }), [json(&ServerMsg::Error { message: REFUSED_BY_PC.into() })]);
        let named = format!("{NOT_ALLOWED_FOR_ROLE}: one_recipient");
        assert_eq!(r.from_supervisor(ServerMsg::Error { message: named.clone() }), [json(&ServerMsg::Error { message: named })]);
        assert_eq!(r.from_supervisor(ServerMsg::Interrupted { session_id: 2 }), [r#"{"type":"interrupted","session_id":2}"#]);
    }

    #[test]
    fn a_sessions_rev_moves_only_when_it_changed() {
        let mut r = relay();
        let out = r.from_supervisor(ServerMsg::Sessions { sessions: vec![info(2), info(3)] });
        assert_eq!(out.len(), 3);
        assert_eq!((r.rev(2), r.rev(3)), (1, 1));
        let mut held = info(3);
        held.held = Some(true);
        r.from_supervisor(ServerMsg::Sessions { sessions: vec![info(2), held] });
        assert_eq!((r.rev(2), r.rev(3)), (1, 2), "only S03 changed");
        r.from_supervisor(ServerMsg::Exited { session_id: 2, exit_code: Some(0), killed: false });
        assert_eq!(r.rev(2), 2);
    }

    #[test]
    fn a_session_that_is_gone_leaves_nothing_behind_and_no_old_revision_counts_again() {
        let mut r = relay();
        for id in 10..200 {
            r.from_supervisor(ServerMsg::Sessions { sessions: vec![info(2), info(id)] });
            r.from_supervisor(sig(id, "a"));
            r.from_supervisor(sig(id, "b"));
        }
        r.from_supervisor(ServerMsg::Sessions { sessions: vec![info(2)] });
        assert_eq!((r.revs.len(), r.signals.len(), r.infos.len()), (1, 0, 1));
        assert_eq!((r.rev(2), r.rev(199)), (1, 0), "the one that stayed kept its own");
        r.from_supervisor(sig(199, "c"));
        assert!(r.rev(199) > 3, "an old revision is good again");
    }

    /// An exit Kaava caused reaches the phone marked so (`killed`), and one of the program's own
    /// unmarked: the phone shows Ended for the first, as the PC does, and Failed only for the second.
    #[test]
    fn an_exit_kaava_caused_reaches_the_phone_marked() {
        let mut r = relay();
        r.from_supervisor(ServerMsg::Sessions { sessions: vec![info(2), info(3)] });
        let killed = r.from_supervisor(ServerMsg::Exited { session_id: 2, exit_code: Some(1), killed: true });
        assert_eq!(serde_json::from_str::<serde_json::Value>(&killed[0]).unwrap(), serde_json::json!({"type": "exited", "session_id": 2, "exit_code": 1, "killed": true}));
        let own = r.from_supervisor(ServerMsg::Exited { session_id: 3, exit_code: Some(1), killed: false });
        assert_eq!(serde_json::from_str::<serde_json::Value>(&own[0]).unwrap(), serde_json::json!({"type": "exited", "session_id": 3, "exit_code": 1}));
    }

    #[test]
    fn one_peek_at_a_time_at_two_frames_a_second_unless_asked_less_and_four_at_most() {
        let mut r = relay();
        assert_eq!(r.from_phone(r#"{"type":"peek_start","session_id":2,"fps":0}"#, true), FromPhone::Supervisor(vec![ClientMsg::PeekStart { session_id: 2, fps: 2 }]));
        assert_eq!(r.from_phone(r#"{"type":"peek_start","session_id":3,"fps":9}"#, true), FromPhone::Supervisor(vec![ClientMsg::PeekStop { session_id: 2 }, ClientMsg::PeekStart { session_id: 3, fps: 4 }]));
        assert_eq!(r.from_phone(r#"{"type":"peek_start","session_id":3,"fps":1}"#, true), FromPhone::Supervisor(vec![ClientMsg::PeekStart { session_id: 3, fps: 1 }]));
    }

    // ---- The Build Map's summary (Task 8) ----

    fn in_folder(id: SessionId, cwd: &str) -> SessionInfo {
        SessionInfo { cwd: Some(cwd.into()), ..info(id) }
    }

    #[test]
    fn a_plan_is_watched_only_for_a_folder_a_forwarded_session_works_in() {
        let mut r = relay();
        let watch = |p: &str| json(&ClientMsg::WatchPlan { path: p.into() });
        assert_eq!(r.from_phone(&watch(r"C:\work\App"), true), not_allowed(), "no session yet");
        r.from_supervisor(ServerMsg::Sessions { sessions: vec![in_folder(2, r"C:\work\App")] });
        // The boundary: as Windows compares paths (case, a trailing separator, `/`), the same folder.
        for same in [r"C:\work\App", r"c:\WORK\app", r"C:\work\App\", "C:/work/App"] {
            assert_eq!(r.from_phone(&watch(same), true), FromPhone::Supervisor(vec![ClientMsg::WatchPlan { path: same.into() }]), "{same}");
        }
        for other in [r"C:\work", r"C:\work\App\docs", r"C:\work\Apps", r"D:\work\App", ""] {
            assert_eq!(r.from_phone(&watch(other), true), not_allowed(), "{other:?}");
        }
        // The session gone from the list: its folder with it.
        r.from_supervisor(ServerMsg::Sessions { sessions: vec![in_folder(3, r"C:\work\Site")] });
        assert_eq!(r.from_phone(&watch(r"C:\work\App"), true), not_allowed());
        assert!(matches!(r.from_phone(&json(&ClientMsg::UnwatchPlan { path: r"C:\work\App".into() }), true), FromPhone::Supervisor(_)), "unwatching is always fine");
    }

    #[test]
    fn a_plan_reaches_the_phone_as_its_summary_only() {
        use kaava_ipc::plan::{BuildPlan, PlanCommit, PlanError, PlanPhase, PlanRevision, PlanTask, TaskCommits, TaskState};
        let mut r = relay();
        let task = PlanTask {
            does: Some("SECRET-DOES".into()),
            fits: Some("SECRET-FITS".into()),
            owner: Some("S02".into()),
            after: vec!["0.9".into()],
            area: Some("SECRET-AREA".into()),
            ticket: Some("SECRET-TICKET".into()),
            branch: Some("SECRET-BRANCH".into()),
            context: vec!["SECRET-CONTEXT".into()],
            merged: Some("SECRET-MERGED".into()),
            // The change-request fields (CM-A0) stay off the phone too.
            changes: vec!["SECRET-CHANGE".into()],
            mockups: vec!["SECRET-SCREEN".into()],
            why: Some("SECRET-WHY".into()),
            split_from: Some("SECRET-SPLIT".into()),
            ..PlanTask::new("1.1", "p1", "The engine", TaskState::Working)
        };
        let plan = BuildPlan {
            title: Some("Kaava".into()),
            phases: vec![PlanPhase { id: "p1".into(), name: "Phase one".into(), goal: Some("SECRET-GOAL".into()), spec: Some("SECRET-SPEC".into()), spec_rev: Some(2) }],
            tasks: vec![task],
            revisions: vec![PlanRevision { at: None, by: None, summary: Some("SECRET-REV".into()), reason: None }],
            dropped: 1,
            v2: true,
            cos: Some(kaava_ipc::plan::PlanCos { folder: Some("SECRET-FOLDER".into()), integration: Some("SECRET-INTEGRATION".into()) }),
            duplicates: vec!["SECRET-DUP".into()],
            changes: vec![kaava_ipc::plan::PlanChange {
                id: "SECRET-C1".into(),
                at: None,
                kind: None,
                summary: Some("SECRET-SUMMARY".into()),
                rev: Some(2),
                state: None,
                reopened: vec![],
                added: vec![],
                cancelled: vec![],
                resplit: vec![],
                mockups: vec![],
                record: Some("SECRET-RECORD".into()),
            }],
        };
        let full = ServerMsg::Plan {
            path: r"C:\work\App".into(),
            file: Some(r"C:\work\App\docs\BUILD-PLAN.md".into()),
            plan: Some(Box::new(plan)),
            error: Some(PlanError { line: Some(7), message: r"SECRET-PARSER C:\work\App".into() }),
            seen_at: Some(5),
            versions: vec![1, 2],
            commits: vec![TaskCommits { task: "1.1".into(), commits: vec![PlanCommit { hash: "SECRET-HASH".into(), subject: "SECRET-SUBJECT".into(), at: None }], more: 0 }],
            source: None,
            changed: vec![],
            frontier: Some(Box::new(kaava_ipc::plan::PlanFrontier { ready: vec!["SECRET-READY".into()], ..Default::default() })),
        };
        let out = r.from_supervisor(full);
        assert_eq!(out.len(), 1, "no session changed");
        let v: serde_json::Value = serde_json::from_str(&out[0]).unwrap();
        assert_eq!(
            v,
            serde_json::json!({
                "type": "plan", "path": r"C:\work\App", "seen_at": 5, "versions": [],
                "error": { "line": 7, "message": PLAN_UNREADABLE },
                "plan": { "title": "Kaava", "phases": [{ "id": "p1", "name": "Phase one" }], "tasks": [{ "id": "1.1", "phase": "p1", "name": "The engine", "state": "working", "owner": "S02" }], "dropped": 1 }
            })
        );
        assert!(!out[0].contains("SECRET"), "{}", out[0]);
    }

    // ---- Start from phone (the plan's "Decided 2026-11-27: start from phone") ----

    const A: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    const B: &str = "1f0e2d3c-4b5a-4968-8776-655443322110";
    const P: &str = "9b2d6c1e-3f4a-4b5c-8d6e-7f8091a2b3c4";

    fn dev() -> kaava_ipc::PhoneDevice {
        kaava_ipc::PhoneDevice { id: "plaintext-test".into(), name: "Test phone".into() }
    }

    /// Kaava Remote: typing goes on, unchanged, only from a proven, paired channel with the
    /// supervisor there; inside `act` it is no action; its answers go back to the phone.
    #[test]
    fn remote_typing_goes_on_only_from_a_paired_channel() {
        let m = r#"{"type":"remote_input","session_id":2,"id":"r1","items":[{"kind":"key","name":"enter"}],"guard":{"not_asking":true}}"#;
        let msg: ClientMsg = serde_json::from_str(m).unwrap();
        let mut r = relay();
        assert_eq!(r.from_phone(m, true), not_allowed(), "no paired device");
        r.device = Some(dev());
        assert_eq!(r.from_phone(m, false), not_allowed(), "the handshake isn't done");
        assert_eq!(r.from_phone(m, true), FromPhone::Supervisor(vec![msg.clone()]));
        assert_eq!(r.from_phone(&act("a1", BasedKind::State, 0, msg), true), act_refused("a1", ActRefusal::NotAllowed));
        // Who the phone is, only the bridge says.
        assert_eq!(r.from_phone(r#"{"type":"remote_device","device":{"id":"someone-else","name":"Not me"}}"#, true), not_allowed());
        r.connected = false;
        assert!(matches!(r.from_phone(m, true), FromPhone::Phone(_)), "not kept for later");
        for back in [ServerMsg::RemoteInputOk { id: "r1".into() }, ServerMsg::RemoteInputRefused { id: "r1".into(), reason: kaava_ipc::RemoteRefusal::Changed }] {
            assert_eq!(r.from_supervisor(back.clone()), [json(&back)]);
        }
    }

    /// A tab's tasks: seen and given only from a paired channel, never inside `act`; the desktop's own
    /// messages about them never; and what the desktop is asked is not told to a phone.
    #[test]
    fn a_task_is_seen_and_given_only_from_a_paired_channel_and_never_brought_in() {
        let mut r = relay();
        for m in [r#"{"type":"task_see","task":7}"#, r#"{"type":"task_give","id":"t1","session_id":2,"agent":"codex","text":"Add tests"}"#] {
            let msg: ClientMsg = serde_json::from_str(m).unwrap();
            r.device = None;
            assert_eq!(r.from_phone(m, true), not_allowed(), "no paired device: {m}");
            r.device = Some(dev());
            assert_eq!(r.from_phone(m, false), not_allowed(), "the handshake isn't done: {m}");
            assert_eq!(r.from_phone(m, true), FromPhone::Supervisor(vec![msg.clone()]));
            assert_eq!(r.from_phone(&act("a1", BasedKind::State, 0, msg), true), act_refused("a1", ActRefusal::NotAllowed));
        }
        for m in [
            r#"{"type":"spawn_task","agent":"codex","cwd":"C:\\","cols":80,"rows":24,"text":"x"}"#,
            r#"{"type":"task_look","copy":"C:\\","diff":true}"#,
            r#"{"type":"task_bring","copy":"C:\\","tree":"0"}"#,
            r#"{"type":"task_remove","copy":"C:\\","lose":true}"#,
            r#"{"type":"task_taken","ask":1,"task":1}"#,
        ] {
            serde_json::from_str::<ClientMsg>(m).unwrap();
            assert_eq!(r.from_phone(m, true), not_allowed(), "{m}");
        }
        let given = ServerMsg::TaskGiven { id: "t1".into(), task: Some(3), refused: None };
        assert_eq!(r.from_supervisor(given.clone()), [json(&given)]);
        assert!(r.from_supervisor(ServerMsg::TaskAsked { ask: 1, session_id: 2, agent: "codex".into(), text: "x".into() }).is_empty());
    }

    /// A critique or a discussion: asked and stopped only from a paired channel, never inside `act`; what
    /// the desktop is asked, and its answer, are the PC's own.
    #[test]
    fn two_agents_are_set_on_one_thing_only_from_a_paired_channel() {
        let mut r = relay();
        assert!(r.welcome("Desk", kaava_ipc::Transport::Tailscale, Some(&["phone_duo".into()])).contains(r#""features":["phone_duo"]"#));
        for m in [r#"{"type":"duo_start","id":"d1","session_id":2,"kind":"critique","text":"Add tests"}"#, r#"{"type":"duo_stop","run":7}"#] {
            let msg: ClientMsg = serde_json::from_str(m).unwrap();
            r.device = None;
            assert_eq!(r.from_phone(m, true), not_allowed(), "no paired device: {m}");
            r.device = Some(dev());
            assert_eq!(r.from_phone(m, false), not_allowed(), "the handshake isn't done: {m}");
            assert_eq!(r.from_phone(m, true), FromPhone::Supervisor(vec![msg.clone()]));
            assert_eq!(r.from_phone(&act("a1", BasedKind::State, 0, msg), true), act_refused("a1", ActRefusal::NotAllowed));
        }
        assert_eq!(r.from_phone(r#"{"type":"duo_taken","ask":1}"#, true), not_allowed());
        let begun = ServerMsg::DuoStarted { id: "d1".into(), refused: None, why: None };
        assert_eq!(r.from_supervisor(begun.clone()), [json(&begun)]);
        assert!(r.from_supervisor(ServerMsg::DuoAsked { ask: 1, session_id: 2, with: None, kind: kaava_ipc::DuoKind::Critique, text: "x".into() }).is_empty());
        assert!(r.from_supervisor(ServerMsg::DuoStopAsked { run: 7 }).is_empty());
    }

    /// Web Push (Task 10): the subscription goes on only from a proven, paired channel, with the
    /// channel's device in place of the phone's word; inside `act` it is no action; its answer goes back.
    #[test]
    fn a_push_subscription_goes_on_only_from_a_paired_channel_with_its_own_device() {
        let sub = r#"{"type":"phone_push","op":"subscribe","subscription":{"endpoint":"https://web.push.apple.com/x","p256dh":"K","auth":"A"},"device":{"id":"ph-someone-else","name":"Not me"}}"#;
        let want = |d: kaava_ipc::PhoneDevice| {
            FromPhone::Supervisor(vec![ClientMsg::PhonePush(kaava_ipc::PhonePush {
                op: kaava_ipc::PushOp::Subscribe,
                subscription: Some(kaava_ipc::PushSubscription { endpoint: "https://web.push.apple.com/x".into(), p256dh: "K".into(), auth: "A".into() }),
                device: Some(d),
                skip_linked: None,
            })])
        };
        // No device proven on this channel (pairing, or the handshake not done): refused.
        let mut r = relay();
        assert_eq!(r.from_phone(sub, true), not_allowed());
        r.device = Some(dev());
        assert_eq!(r.from_phone(sub, false), not_allowed(), "before the handshake is complete");
        assert_eq!(r.from_phone(sub, true), want(dev()));
        assert_eq!(r.from_phone(r#"{"type":"phone_push","op":"state"}"#, true), FromPhone::Supervisor(vec![ClientMsg::PhonePush(kaava_ipc::PhonePush { op: kaava_ipc::PushOp::State, subscription: None, device: Some(dev()), skip_linked: None })]));
        // The skip switch passes the same way, with the channel's device.
        assert_eq!(
            r.from_phone(r#"{"type":"phone_push","op":"skip_linked","skip_linked":true,"device":{"id":"ph-someone-else","name":"Not me"}}"#, true),
            FromPhone::Supervisor(vec![ClientMsg::PhonePush(kaava_ipc::PhonePush { op: kaava_ipc::PushOp::SkipLinked, subscription: None, device: Some(dev()), skip_linked: Some(true) })])
        );
        // Never as an action, never queued.
        let m: ClientMsg = serde_json::from_str(sub).unwrap();
        assert_eq!(r.from_phone(&act("p1", BasedKind::State, 0, m), true), act_refused("p1", ActRefusal::NotAllowed));
        r.connected = false;
        assert_eq!(r.from_phone(sub, true), FromPhone::Phone(json(&ServerMsg::Error { message: REFUSED_BY_PC.into() })));
        // Send test is the desktop's.
        r.connected = true;
        assert_eq!(r.from_phone(r#"{"type":"phone_push_test","device_id":"plaintext-test"}"#, true), not_allowed());
        let answer = ServerMsg::PhonePush(kaava_ipc::PhonePushState { key: "BK".into(), on: true, refused: None, skip_linked: false });
        assert_eq!(r.from_supervisor(answer.clone()), vec![json(&answer)]);
    }

    fn options(on: bool) -> ServerMsg {
        use kaava_ipc::{StartBinder, StartOptions, StartProfile, StartResumable};
        if !on {
            return ServerMsg::StartOptions(StartOptions { on: false, binders: vec![], profiles: vec![], resumable: vec![] });
        }
        ServerMsg::StartOptions(StartOptions {
            on: true,
            binders: vec![StartBinder { id: A.into(), name: "App".into(), folder: r"C:\work\App".into(), isolate: true }, StartBinder { id: B.into(), name: "Notes".into(), folder: r"C:\work\Notes".into(), isolate: false }],
            profiles: vec![StartProfile { id: P.into(), name: "DeepSeek".into() }],
            resumable: vec![StartResumable { session_id: 4, conversation_id: "475f712f-ca6b-429a-b5e9-acf779222fa9".into(), folder: r"C:\work\App".into() }],
        })
    }

    fn start(binder: &str, profile: Option<&str>, isolated: bool) -> ClientMsg {
        ClientMsg::StartSession(kaava_ipc::StartSession { binder_id: binder.into(), profile_id: profile.map(str::to_owned), isolated, device: None })
    }

    fn sent(binder: &str, profile: Option<&str>, isolated: bool) -> FromPhone {
        FromPhone::Supervisor(vec![ClientMsg::StartSession(kaava_ipc::StartSession { binder_id: binder.into(), profile_id: profile.map(str::to_owned), isolated, device: Some(dev()) })])
    }

    fn starter() -> Relay {
        let mut r = relay();
        r.device = Some(dev());
        r
    }

    #[test]
    fn a_start_goes_on_only_with_the_last_options_ids_and_the_channels_own_device() {
        let mut r = starter();
        let go = |r: &mut Relay, rev, m| r.from_phone(&act("s1", BasedKind::Options, rev, m), true);
        assert_eq!(go(&mut r, 0, start(A, None, false)), act_refused("s1", ActRefusal::NotAllowed), "no options yet");
        assert_eq!(r.from_supervisor(options(true)).len(), 1, "forwarded, no rev of its own");
        assert_eq!(go(&mut r, 1, start(A, None, false)), sent(A, None, false));
        assert_eq!(go(&mut r, 1, start(A, Some(P), true)), sent(A, Some(P), true));
        assert_eq!(go(&mut r, 1, start(B, Some(kaava_ipc::YOUR_ENVIRONMENT), false)), sent(B, Some("default"), false));
        // A sheet shown before the last options, or after (a guess): stale.
        assert_eq!(go(&mut r, 0, start(A, None, false)), act_refused("s1", ActRefusal::Stale));
        assert_eq!(go(&mut r, 2, start(A, None, false)), act_refused("s1", ActRefusal::Stale));
        // Look-alike ids are no ids of the list.
        for id in [A.to_uppercase(), format!("{A} "), format!(" {A}"), format!("{A}\u{0}"), A[..35].to_owned(), format!("{A}/.."), String::new(), r"C:\work\App".into(), "App".into()] {
            assert_eq!(go(&mut r, 1, start(&id, None, false)), act_refused("s1", ActRefusal::Stale), "{id:?}");
        }
        for p in [P.to_uppercase(), "Default".into(), "DeepSeek".into(), String::new()] {
            assert_eq!(go(&mut r, 1, start(A, Some(&p), false)), act_refused("s1", ActRefusal::Stale), "{p:?}");
        }
        // Isolated only where offered.
        assert_eq!(go(&mut r, 1, start(B, None, true)), act_refused("s1", ActRefusal::NotAllowed));
        // The phone's own device is never sent on: the channel's is.
        let mut m = start(A, None, false);
        if let ClientMsg::StartSession(s) = &mut m {
            s.device = Some(kaava_ipc::PhoneDevice { id: "someone-else".into(), name: "Not me".into() });
        }
        assert_eq!(go(&mut r, 1, m), sent(A, None, false));
        // Another kind of basis, or no device on the channel: refused.
        assert_eq!(r.from_phone(&act("s1", BasedKind::State, 1, start(A, None, false)), true), act_refused("s1", ActRefusal::NotAllowed));
        assert_eq!(r.from_phone(&act("s1", BasedKind::Review, 1, start(A, None, false)), true), act_refused("s1", ActRefusal::NotAllowed));
        assert_eq!(r.from_phone(&act("s1", BasedKind::Options, 1, ClientMsg::Interrupt { session_id: 2 }), true), act_refused("s1", ActRefusal::NotAllowed));
        r.device = None;
        assert_eq!(go(&mut r, 1, start(A, None, false)), act_refused("s1", ActRefusal::NotAllowed));
        r.device = Some(dev());
        // Off on the PC: nothing goes, whatever the phone held.
        r.from_supervisor(options(false));
        assert_eq!(go(&mut r, 2, start(A, None, false)), act_refused("s1", ActRefusal::NotAllowed));
        // Not connected: never queued.
        r.from_supervisor(options(true));
        r.connected = false;
        assert_eq!(go(&mut r, 3, start(A, None, false)), act_refused("s1", ActRefusal::NotConnected));
        // Outside `act`: refused as any action.
        r.connected = true;
        assert_eq!(r.from_phone(&json(&start(A, None, false)), true), not_allowed());
    }

    #[test]
    fn a_resume_goes_on_only_for_a_session_the_options_named_on_its_state_now() {
        let mut r = starter();
        r.from_supervisor(options(true));
        let resume = |id| ClientMsg::ResumeSession(kaava_ipc::ResumeSession { session_id: id, device: None });
        let want = |id| FromPhone::Supervisor(vec![ClientMsg::ResumeSession(kaava_ipc::ResumeSession { session_id: id, device: Some(dev()) })]);
        assert_eq!(r.from_phone(&act("s2", BasedKind::State, 0, resume(4)), true), want(4));
        assert_eq!(r.from_phone(&act("s2", BasedKind::State, 0, resume(5)), true), act_refused("s2", ActRefusal::Stale), "not in the list");
        r.from_supervisor(ServerMsg::Exited { session_id: 4, exit_code: Some(1), killed: false });
        assert_eq!(r.from_phone(&act("s2", BasedKind::State, 0, resume(4)), true), act_refused("s2", ActRefusal::Stale), "its state moved on");
        assert_eq!(r.from_phone(&act("s2", BasedKind::State, 1, resume(4)), true), want(4));
        assert_eq!(r.from_phone(&act("s2", BasedKind::Options, 1, resume(4)), true), act_refused("s2", ActRefusal::NotAllowed));
        r.device = None;
        assert_eq!(r.from_phone(&act("s2", BasedKind::State, 1, resume(4)), true), act_refused("s2", ActRefusal::NotAllowed), "no device");
        r.device = Some(dev());
        r.from_supervisor(options(false));
        assert_eq!(r.from_phone(&act("s2", BasedKind::State, 1, resume(4)), true), act_refused("s2", ActRefusal::NotAllowed));
    }

    /// The smuggling fuzz: acts whose JSON adds a path, a command, arguments or environment at
    /// every level, or swaps in look-alikes. Whatever comes in, what goes to the supervisor is a
    /// refusal or exactly one of the canonical starts: an id from the list, no field but its own,
    /// the channel's device.
    #[test]
    fn no_field_the_phone_adds_ever_reaches_the_supervisor() {
        use serde_json::{Value, json as j};
        let extras: Vec<(&str, Value)> = vec![
            ("cwd", j!(r"C:\Windows\System32")),
            ("folder", j!(r"\\server\share")),
            ("path", j!(r"..\..\..")),
            ("program", j!("shell")),
            ("command", j!("powershell -c calc")),
            ("args", j!(["--dangerously-skip-permissions"])),
            ("argv", j!(["claude", "--continue"])),
            ("env", j!({ "ANTHROPIC_BASE_URL": "https://evil.example" })),
            ("set", j!([{ "name": "PATH", "value": r"C:\evil" }])),
            ("mode", j!("fork")),
            ("name", j!("--continue")),
            ("profile", j!({ "set": [{ "name": "X", "value": "y" }] })),
            ("cols", j!(80)),
        ];
        let base_start = j!({ "type": "start_session", "binder_id": A, "profile_id": P, "isolated": true });
        let base_resume = j!({ "type": "resume_session", "session_id": 4 });
        let mut cases: Vec<Value> = Vec::new();
        for (kind, base) in [("options", &base_start), ("state", &base_resume)] {
            let act = |msg: Value| j!({ "type": "act", "id": "f1", "based_on": { "kind": kind, "rev": 1 }, "msg": msg });
            for (k, v) in &extras {
                let mut m = base.clone();
                m[*k] = v.clone();
                cases.push(act(m)); // beside the message's own fields
                let mut m = base.clone();
                let mut d = j!({ "id": "x", "name": "y" });
                d[*k] = v.clone();
                m["device"] = d;
                cases.push(act(m)); // inside the device
                let mut a = act(base.clone());
                a[*k] = v.clone();
                cases.push(a); // beside the act's
                let mut a = act(base.clone());
                a["based_on"][*k] = v.clone();
                cases.push(a); // inside based_on
            }
            // Look-alike tags.
            for t in ["start_sessions", "Start_session", "spawn", "spawn_isolated", "resume_agent", "resume"] {
                let mut m = base.clone();
                m["type"] = j!(t);
                cases.push(act(m));
            }
        }
        for v in [j!(7), j!([A]), j!({ "id": A }), j!(null), j!(r"C:\work\App")] {
            let mut m = base_start.clone();
            m["binder_id"] = v;
            cases.push(j!({ "type": "act", "id": "f2", "based_on": { "kind": "options", "rev": 1 }, "msg": m }));
        }
        let started = sent(A, Some(P), true);
        let resumed = FromPhone::Supervisor(vec![ClientMsg::ResumeSession(kaava_ipc::ResumeSession { session_id: 4, device: Some(dev()) })]);
        let (mut went, mut held) = (0, 0);
        for c in &cases {
            let mut r = starter();
            r.from_supervisor(options(true));
            r.from_supervisor(ServerMsg::Exited { session_id: 4, exit_code: Some(1), killed: false }); // S04's rev is 1
            let out = r.from_phone(&c.to_string(), true);
            match &out {
                FromPhone::Supervisor(_) => {
                    assert!(out == started || out == resumed, "{c} became {out:?}");
                    // Only a field beside the act's or its basis's is ignored: none beside the start's
                    // own (a device of the phone's own shape is replaced by the channel's, above).
                    let own = ["type", "binder_id", "profile_id", "isolated", "session_id", "device"];
                    assert!(c["msg"].as_object().unwrap().keys().all(|k| own.contains(&k.as_str())), "{c}");
                    went += 1;
                }
                FromPhone::Phone(_) => held += 1,
                other => panic!("{c}: {other:?}"),
            }
        }
        assert!(went > 0 && held > 0, "the fuzz had both kinds ({went} went, {held} held)");
    }
}
