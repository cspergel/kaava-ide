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
    infos: HashMap<SessionId, SessionInfo>,
    signals: HashMap<SessionId, Signals>,
    /// The session this phone peeks at.
    peeking: Option<SessionId>,
}

/// A session's last forwarded `signals`.
#[derive(Debug, Clone, PartialEq)]
struct Signals {
    title: Option<String>,
    cursor_hidden: bool,
    progress: Option<kaava_ipc::Progress>,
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
    turned && !bell && told.cursor_hidden == next.cursor_hidden && told.progress == next.progress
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
        | M::Error { .. } => true,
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
        | M::Repo { .. }
        | M::Timeline { .. }
        | M::TimelineEvent { .. }
        | M::TimelineAt { .. }
        | M::StatuslineSnippet { .. }
        | M::Plan { .. }
        | M::PlanVersion { .. }
        | M::PlanHistory { .. }
        | M::PlanTaskFiles { .. }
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
        | M::Agents { .. }
        | M::PushChannels { .. }
        | M::PushRefused { .. } => false,
    }
}

/// The features the phone is told of: the supervisor's that the bridge forwards something of.
pub const PHONE_FEATURES: &[&str] = &[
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
];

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
        if kaava_ipc::bridge::rule(&msg) != Rule::Read {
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
            ServerMsg::Signals { session_id, title, cursor_hidden, progress, bell } => {
                let next = Signals { title: title.clone(), cursor_hidden, progress };
                // The glyph's turn alone (or nothing new) is dropped, and is what the phone's title is
                // compared with next: Working starting or stopping still goes.
                let told = self.signals.insert(session_id, next.clone());
                if told.is_some_and(|told| !bell && (told == next || glyph_turn_only(&told, &next, bell))) {
                    return Vec::new();
                }
                changed.push(session_id);
                ServerMsg::Signals { session_id, title, cursor_hidden, progress, bell }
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
                ServerMsg::Sessions { sessions }
            }
            ServerMsg::Spawned { session } => {
                changed.push(session.session_id);
                self.infos.insert(session.session_id, session.clone());
                ServerMsg::Spawned { session }
            }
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
            let rev = self.revs.entry(id).or_insert(0);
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
        ServerMsg::Signals { session_id: id, title: Some(title.into()), cursor_hidden: false, progress: None, bell: false }
    }

    fn act(id: &str, kind: BasedKind, rev: u64, msg: ClientMsg) -> String {
        json(&PhoneMsg::Act { id: id.into(), based_on: BasedOn { kind, rev }, msg })
    }

    fn info(id: SessionId) -> SessionInfo {
        SessionInfo { session_id: id, title: "S02 · Claude Code".into(), program: Program::Claude, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, agent: None }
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
        let bell = ServerMsg::Signals { session_id: 2, title: Some("◑ Fixing tests".into()), cursor_hidden: false, progress: None, bell: true };
        assert_eq!(r.from_supervisor(bell).len(), 2, "a bell");
        assert_eq!(r.from_supervisor(sig(2, "✳ Fixing tests")).len(), 2, "Working stops: sent");
        assert_eq!(r.from_supervisor(sig(3, "◑ Other")).len(), 2, "per session");
    }

    #[test]
    fn only_the_plans_messages_reach_the_phone_and_errors_say_a_fixed_reason() {
        let mut r = relay();
        assert!(r.from_supervisor(ServerMsg::Welcome { supervisor_version: "0".into(), features: vec![] }).is_empty());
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
}
