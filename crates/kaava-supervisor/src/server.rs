//! The supervisor's WebSocket server: token-authenticated, loopback only.
//!
//! Control messages are JSON text frames ([`ClientMsg`] / [`ServerMsg`]); PTY output goes out as
//! binary frames in the [`kaava_ipc::frame`] format. Each connection has one writer task that owns
//! the socket and sends what the connection's [`Backlog`] holds: per attachment, its `Attached`,
//! its replay frame, `Exited` if the session has ended, and then its live output, always in that
//! order. The replay frame is a snapshot of the session's screen (`attached` carries its size;
//! the raw scrollback, with no size, only for a session whose engine failed), and it is sent even
//! when it is empty (header only), so a client never has to infer which frame is the replay. Sessions queue their output in the backlog directly;
//! the writer sends as soon as anything is queued (a lone keystroke echo is never held back), and
//! takes the client's visible session first (see [`crate::backlog`]).
//!
//! # Slow clients: bounded output
//!
//! Each connection counts the output bytes queued toward it (live output and replays) until they
//! are written to its socket, and may not hold more than [`ServerConfig::max_queued_output`]
//! ([`MAX_QUEUED_OUTPUT`] by default: 8 MiB, several snapshots' worth). Output that would pass
//! it *overruns* the sessions responsible for the backlog on that connection, largest share first,
//! the visible session and the one last typed into last ([`crate::backlog`]): their live stream
//! there stops, and their output still queued there is dropped unsent. Once less than
//! [`ServerConfig::resync_below`] ([`RESYNC_BELOW`]) is queued, the server re-attaches an overrun
//! session exactly as for a client's `attach` (snapshot and subscription taken atomically):
//! `Attached`, a snapshot of the screen as one replay frame, `Exited` if the session has ended, then live
//! output again. Overrun sessions are resynced one at a time, the visible one first, each after
//! the previous replay has drained. The PTY reader is never held up, and other connections,
//! including other clients of the same session, are unaffected.
//!
//! **Protocol:** a client can therefore receive an `Attached` it did not ask for, for a session it
//! is already attached to, at any time. It handles it exactly like the reply to its own
//! re-attach: reset that session's terminal, then write the replay that follows.
//!
//! # Hidden tabs: pause and resume
//!
//! A client that shows one tab need not parse the others' heavy output. `pause` (feature
//! [`FEATURE_PAUSE`]) says the client does not show the session ([`SessionManager::pause`]): the
//! supervisor streams it on while its output is light, so the client's terminal answers its
//! queries live, and holds it while it is heavy (a flood): the client is then told only that new
//! output came (`Activity`, once per pause) and that the session ended (`Exited`), the supervisor
//! answers the queries in output only held attachments see, and once the session is light again
//! the tab is caught up by itself (`Attached` with `catch_up`) and streams on (see
//! [`crate::session`]). `resume` (the tab is shown) is answered by `Attached` and a frame,
//! atomically as an attach: for a tab that streamed while hidden, `catch_up` and an empty frame;
//! for a held one, only what came since the client last got the session's output (`catch_up`),
//! when the raw scrollback still holds all of it and it is at most `session::CATCH_UP_MAX`, else a
//! snapshot ([`SessionManager::resume`]).
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use futures_util::{Sink, SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, FEATURE_FOCUS, FEATURE_KITTY, FEATURE_PAUSE, FEATURE_PERSIST, FEATURE_SIGNALS, FEATURE_SNAPSHOT, ServerMsg, SessionId};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Notify, OwnedSemaphorePermit, Semaphore, mpsc::unbounded_channel},
};
use tokio_tungstenite::{
    accept_hdr_async_with_config,
    tungstenite::{
        Message,
        handshake::server::{ErrorResponse, Request, Response},
        http::{StatusCode, header::ORIGIN},
        protocol::WebSocketConfig,
    },
};

pub use crate::backlog::MAX_FRAME_BYTES;
use crate::{
    dll_search::ConsoleHost,
    programs,
    session::{Backlog, Hidden, Lane, SessionManager},
    state::records,
};

/// A client must complete the WebSocket handshake and its `hello` within this time.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Most output bytes queued toward one connection (live output: snapshots and catch-ups are not
/// held to it).
pub const MAX_QUEUED_OUTPUT: usize = 8 << 20;
/// An overrun session is resynced once less than this is queued toward its connection.
pub const RESYNC_BELOW: usize = 1 << 20;
/// How often an overrun hidden session's output is looked at, to see whether it has quietened.
pub const RESYNC_CHECK: Duration = Duration::from_millis(250);
/// An overrun hidden session that wrote no more than this since the last check (about 256 KiB/s)
/// has quietened down and is resynced. One that writes more would only be overrun again: each
/// resync sends a snapshot of its screen and history, which for a flood is about a megabyte the client cannot keep up
/// with anyway, ahead of the visible session's output.
pub const RESYNC_QUIET_BYTES: u64 = 64 * 1024;
/// Largest message (and frame: clients send messages unfragmented) a client may send; a paste
/// is one `input` message.
pub const MAX_MESSAGE_BYTES: usize = 32 << 20;
/// Most connections that may be between accept and a valid `hello` at once.
pub const MAX_UNAUTHENTICATED: usize = 16;
/// Pause after a failed accept (out of handles, say), so the loop does not spin on it.
const ACCEPT_ERROR_PAUSE: Duration = Duration::from_millis(50);
/// The socket's send buffer (`SO_SNDBUF`). Windows otherwise grows it for a client that reads
/// slowly, and every byte in it is sent before anything the backlog would put first.
pub const SEND_BUFFER: usize = 64 * 1024;
/// On shutdown, how long to wait for spawns already under way before ending every session.
pub const SPAWN_DRAIN: Duration = Duration::from_secs(3);

/// Origins a browser client may connect from: the Kaava webview (Task 11). Tauri 2 serves the
/// app as `http://tauri.localhost` on Windows (`https://` with `useHttpsScheme`; `tauri://localhost`
/// elsewhere), and `pnpm tauri dev` loads it from the Vite dev server. Clients that are not
/// browsers send no `Origin` and are let through; any other web page is refused before it can
/// try a token. The desktop app works out its own origin from tauri.conf.json (`app_url` in
/// apps/desktop/src-tauri/src/lib.rs), and a test there checks that every one is in this list.
pub const ALLOWED_ORIGINS: &[&str] = &["http://tauri.localhost", "https://tauri.localhost", "tauri://localhost", "http://localhost:1420"];

#[derive(Clone)]
pub struct ServerConfig {
    pub hello_timeout: Duration,
    pub max_queued_output: usize,
    pub resync_below: usize,
    /// See [`crate::backlog::MAX_QUEUE_AGE`].
    pub max_queue_age: Duration,
    /// How often overrun hidden sessions are looked at ([`RESYNC_CHECK`] by default). Each is
    /// still judged over at least a whole [`RESYNC_CHECK`], however often it is looked at.
    pub resync_check_every: Duration,
    /// See [`crate::backlog::HIDDEN_LINGER`].
    pub hidden_linger: Duration,
    pub max_unauthenticated: usize,
    /// Test hook: each authenticated connection's output backlog, in the order they authenticated.
    pub backlogs: Option<Arc<Mutex<Vec<Arc<Backlog>>>>>,
    /// Test hook: the address `serve` checks is loopback, instead of the listener's own. Lets a
    /// test prove the check is applied without binding outside loopback (which makes Windows
    /// Defender Firewall prompt for every rebuilt test binary). `None` everywhere else.
    pub checked_addr: Option<SocketAddr>,
    /// Test hook (project binders): the server's binders hub, once it is made.
    pub binders_hub: Option<Arc<Mutex<Option<Arc<crate::binders::hub::Hub>>>>>,
    /// Where `kaava-bridge.exe` is, for the `phone` setting (the phone companion plan, Task 5).
    /// `None`: Phone can't be turned on (an in-process server that doesn't ask for it).
    pub bridge: Option<crate::bridge_host::BridgeConfig>,
    /// Test hook (the Windows notification): the folder its Start-menu shortcut goes in, and the
    /// desktop exe it points at. `None`: the user's Start menu's Programs and the exe beside the
    /// supervisor. Tests give a temporary folder: never the real Start menu.
    pub start_menu: Option<(std::path::PathBuf, std::path::PathBuf)>,
    /// Test hook: Windows, faked, for the toasts (`None`: Windows itself).
    pub toast_os: Option<Arc<dyn crate::notify::toast::Os>>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            hello_timeout: HELLO_TIMEOUT,
            max_queued_output: MAX_QUEUED_OUTPUT,
            resync_below: RESYNC_BELOW,
            max_queue_age: crate::backlog::MAX_QUEUE_AGE,
            resync_check_every: RESYNC_CHECK,
            hidden_linger: crate::backlog::HIDDEN_LINGER,
            max_unauthenticated: MAX_UNAUTHENTICATED,
            backlogs: None,
            checked_addr: None,
            binders_hub: None,
            bridge: None,
            start_menu: None,
            toast_os: None,
        }
    }
}

fn text(m: &ServerMsg) -> Message {
    Message::Text(serde_json::to_string(m).expect("ServerMsg serializes").into())
}

/// A fresh connection token: 244 random bits (two v4 UUIDs, 122 random bits each, as 64 hex
/// characters). Written only to the user's endpoint file; never logged.
pub fn new_token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// What `welcome` lists, given the console host the sessions run under and whether the state
/// database is open (`persist`). The kitty keyboard protocol reaches the terminal only under the
/// bundled OpenConsole: the inbox conhost answers or swallows it itself, so a client told "kitty"
/// there would wait for flags that never come.
pub fn features(host: Option<&ConsoleHost>, persist: bool) -> Vec<String> {
    let kitty = matches!(host, Some(ConsoleHost::Bundled(_)));
    // The review's marks are rows in `state.db`: offered only with it (the review cards plan, Task 5).
    // So is the timeline (its frames and git points are rows there too).
    [FEATURE_FOCUS, FEATURE_KITTY, FEATURE_PAUSE, FEATURE_SNAPSHOT, FEATURE_SIGNALS, FEATURE_PERSIST, kaava_ipc::FEATURE_AGENT_LINK, kaava_ipc::FEATURE_WORKTREE, kaava_ipc::FEATURE_SPY, kaava_ipc::FEATURE_SPY_BATCH, kaava_ipc::FEATURE_REPO, kaava_ipc::FEATURE_REVIEW, kaava_ipc::FEATURE_COLLISIONS, kaava_ipc::FEATURE_PEEK, kaava_ipc::FEATURE_COMPOSE, kaava_ipc::FEATURE_TIMELINE, kaava_ipc::FEATURE_PLAN, kaava_ipc::FEATURE_INTERRUPT, kaava_ipc::FEATURE_ISOLATE, kaava_ipc::FEATURE_BINDERS, kaava_ipc::FEATURE_PROFILES, kaava_ipc::FEATURE_PROJECT_MODEL, kaava_ipc::FEATURE_AGENT_FILES, kaava_ipc::FEATURE_TRIGGERS, kaava_ipc::FEATURE_BRIDGE_ROLE, kaava_ipc::FEATURE_REMOTE_LINK, kaava_ipc::FEATURE_AGENTS, kaava_ipc::FEATURE_CONVERSATIONS, kaava_ipc::FEATURE_RESUME_IN_AGENT, kaava_ipc::FEATURE_HOOKS, kaava_ipc::missions::FEATURE_MISSIONS, kaava_ipc::cards::FEATURE_CARDS, kaava_ipc::cards::FEATURE_TURN_CARDS]
        .into_iter()
        // The Build Map's timeline, evidence and sources, and the shown permission mode (the
        // controller plan, M2.6-M2.9).
        .chain([kaava_ipc::FEATURE_PLAN_HISTORY, kaava_ipc::FEATURE_PLAN_FILES, kaava_ipc::FEATURE_PLAN_SOURCE, kaava_ipc::FEATURE_PERMISSION_MODE])
        // Playbooks and their runs (the controller plan, M2.2).
        .chain([kaava_ipc::FEATURE_PLAYBOOKS])
        // A project folder's planning files (planning presets for an existing project).
        .chain([kaava_ipc::FEATURE_PLAN_SURVEY])
        // Run plan…'s read (the walkthrough): a folder's plan files and shape, read-only.
        .chain([kaava_ipc::FEATURE_PLAN_FIND])
        // Agent teams, read-only, when the user runs them (the controller plan, M3.1).
        .chain([kaava_ipc::FEATURE_AGENT_TEAMS])
        // The Chief of Staff (its plan, §5): its settings and dismissals are rows in `state.db`.
        .chain([kaava_ipc::FEATURE_COS, kaava_ipc::FEATURE_COS_WORKTREE])
        // Change requests (docs/plans/2026-11-29-change-requests-and-mockups.md, §5): only with `cos`.
        .chain([kaava_ipc::FEATURE_COS_CHANGES])
        // Smart mode (the Chief of Staff plan, Part S): its ledger is rows in `state.db` too.
        .chain([kaava_ipc::FEATURE_SMART])
        // Shell profiles' command in a shell `spawn`, and their suggestions (kaava_ipc::shell):
        // with or without `state.db` (a profile kept there is its own feature's).
        .chain([kaava_ipc::FEATURE_SHELL_COMMAND])
        // ACP agents (the ACP plan, §4): with or without `state.db` (Resume needs it; a session doesn't).
        .chain([kaava_ipc::FEATURE_ACP])
        // Found 2026-12-15: spawns answered with their request's id (`request` / `answer`).
        .chain([kaava_ipc::FEATURE_SPAWN_REQ, kaava_ipc::FEATURE_SPAWN_KEY, kaava_ipc::FEATURE_LINKS_TOLD])
        // Kaava Remote (docs/design/phone-remote): understood; it does nothing until its setting is on.
        .chain([kaava_ipc::FEATURE_PHONE_REMOTE, kaava_ipc::FEATURE_PHONE_TALK, kaava_ipc::FEATURE_PHONE_SCROLL, kaava_ipc::FEATURE_PHONE_STEPS, kaava_ipc::FEATURE_PHONE_SHELLS, kaava_ipc::FEATURE_PHONE_TASKS, kaava_ipc::FEATURE_PHONE_DUO, kaava_ipc::FEATURE_PHONE_PHOTOS, kaava_ipc::FEATURE_ANSWER_DESK, kaava_ipc::FEATURE_REVIEW_HELPER, kaava_ipc::FEATURE_TASK, kaava_ipc::FEATURE_TALK_DESK, kaava_ipc::FEATURE_SENT_RUNS, kaava_ipc::FEATURE_SPAWN_FIRST])
        // Project binders are rows in `state.db` too (their plan, PB6), and so are launch profiles
        // and the key store (the adapters plan, Task B3), and playbooks and runs (MC19).
        .filter(|f| (kitty || *f != FEATURE_KITTY) && (persist || (*f != FEATURE_PERSIST && *f != kaava_ipc::FEATURE_REVIEW && *f != kaava_ipc::FEATURE_TIMELINE && *f != kaava_ipc::FEATURE_BINDERS && *f != kaava_ipc::FEATURE_PROFILES && *f != kaava_ipc::FEATURE_PROJECT_MODEL && *f != kaava_ipc::FEATURE_AGENT_FILES && *f != kaava_ipc::FEATURE_PLAYBOOKS && *f != kaava_ipc::FEATURE_COS && *f != kaava_ipc::FEATURE_COS_WORKTREE && *f != kaava_ipc::FEATURE_COS_CHANGES && *f != kaava_ipc::FEATURE_MOCKUPS && *f != kaava_ipc::FEATURE_SMART)))
        .map(String::from)
        .collect()
}

/// Compares without an early exit, so the time taken says nothing about how much of a guess was
/// right. The length is not secret (every token is 64 characters).
fn token_matches(got: &str, want: &str) -> bool {
    let (got, want) = (got.as_bytes(), want.as_bytes());
    if got.len() != want.len() {
        return false;
    }
    let diff = got.iter().zip(want).fold(0u8, |acc, (a, b)| acc | (a ^ b));
    std::hint::black_box(diff) == 0
}

/// The server must never be reachable from another machine.
pub fn check_loopback(addr: SocketAddr) -> Result<()> {
    if addr.ip().is_loopback() { Ok(()) } else { bail!("refusing to serve on non-loopback address {addr}") }
}

/// The WebSocket handshake callback: refuses (403) any browser page but the Kaava webview.
// The signature is tungstenite's `Callback`, whose error type is a whole HTTP response.
#[allow(clippy::result_large_err)]
fn check_origin(req: &Request, resp: Response) -> Result<Response, ErrorResponse> {
    match req.headers().get(ORIGIN) {
        None => Ok(resp),
        Some(origin) if ALLOWED_ORIGINS.iter().any(|a| origin.as_bytes().eq_ignore_ascii_case(a.as_bytes())) => Ok(resp),
        Some(_) => {
            let mut refused = ErrorResponse::new(Some("origin not allowed".into()));
            *refused.status_mut() = StatusCode::FORBIDDEN;
            Err(refused)
        }
    }
}

/// Spawns under way, so a shutdown can wait for them; once closed, no new one starts.
#[derive(Default)]
struct Spawns {
    state: Mutex<SpawnState>,
    idle: Notify,
}

#[derive(Default)]
struct SpawnState {
    closed: bool,
    running: usize,
}

struct SpawnGuard(Arc<Spawns>);

impl Spawns {
    fn begin(self: &Arc<Self>) -> Option<SpawnGuard> {
        let mut s = self.state.lock().unwrap();
        if s.closed {
            return None;
        }
        s.running += 1;
        Some(SpawnGuard(Arc::clone(self)))
    }

    /// Refuses new spawns and waits for those under way.
    async fn close_and_wait(&self) {
        self.state.lock().unwrap().closed = true;
        loop {
            let idle = self.idle.notified();
            tokio::pin!(idle);
            idle.as_mut().enable();
            if self.state.lock().unwrap().running == 0 {
                return;
            }
            idle.await;
        }
    }
}

impl Drop for SpawnGuard {
    fn drop(&mut self) {
        let mut s = self.0.state.lock().unwrap();
        s.running -= 1;
        if s.running == 0 {
            self.0.idle.notify_waiters();
        }
    }
}

/// What every connection shares.
struct Shared {
    token: Arc<str>,
    manager: Arc<SessionManager>,
    shutdown: Arc<Notify>,
    spawns: Arc<Spawns>,
    config: ServerConfig,
    /// What `welcome` lists ([`features`]).
    features: Vec<String>,
    /// Repositories watched for clients ([`kaava_ipc::FEATURE_REPO`]): one watch per worktree.
    repos: Arc<crate::repo::watch::RepoHub>,
    /// The review marks' watchers ([`kaava_ipc::FEATURE_REVIEW`]).
    reviews: Arc<crate::review::marks::Hub>,
    /// The timelines shown, and the git points' capture ([`kaava_ipc::FEATURE_TIMELINE`]).
    timeline: Arc<crate::timeline::hub::Hub>,
    /// The Build Map's plan files watched ([`kaava_ipc::FEATURE_PLAN`]; the controller plan, M1.5).
    plans: Arc<crate::plan_watch::PlanHub>,
    /// The Chief of Staff folders watched ([`kaava_ipc::FEATURE_COS`]; its plan, §5).
    cos: Arc<crate::cos::watch::CosHub>,
    /// The inbox, the image reads and Capture ([`kaava_ipc::FEATURE_MOCKUPS`]; the change-request
    /// plan, §5): only with `state.db`.
    mockups: Option<Arc<crate::mockups::Hub>>,
    /// Agent teams, read-only, when the user runs them ([`kaava_ipc::FEATURE_AGENT_TEAMS`]; M3.1).
    teams: Arc<crate::agents::claude::teams::TeamsHub>,
    /// Project binders ([`kaava_ipc::FEATURE_BINDERS`]; their plan, Task 4): only with `state.db`.
    binders: Option<Arc<crate::binders::hub::Hub>>,
    /// Push channels ([`kaava_ipc::FEATURE_PUSH`]; the phone companion plan, Part 1): only with
    /// `state.db`. Off (no client, no sink, no task) until the user turns one on.
    push: Option<Arc<crate::notify::Push>>,
    /// `watch_triggers` connections and their sinks' tokens ([`kaava_ipc::FEATURE_TRIGGERS`]).
    trigger_watch: std::sync::Mutex<Vec<(std::sync::Weak<Backlog>, u64)>>,
    /// `kaava-bridge.exe`, run only while the `phone` setting is `on` (the phone companion plan, Task 5).
    bridge: Arc<crate::bridge_host::BridgeHost>,
    /// Pairing a phone and the paired devices (phone_pair.rs, Task 6): only with `state.db`.
    pairing: Option<Arc<crate::phone_pair::Hub>>,
    /// Web Push to the installed phone app (phone_push.rs, Task 10): only with `state.db`.
    phone_push: Option<Arc<crate::phone_push::Hub>>,
    /// Start from phone (phone_start.rs): the rate limit, the options' watchers, the desktops.
    starts: crate::phone_start::Hub,
    /// The starts asked with a key, and their answers ([`SpawnKeys`]).
    keys: Arc<SpawnKeys>,
    /// Kaava Remote: the desktop's projects and names, for phones (desk.rs).
    desk: crate::desk::Desk,
    /// The Windows notification (notify/toast.rs; the review cards plan, Task 9): on Windows with
    /// `state.db`. Off (no sink, no notifier) unless the `os_notify` setting is on.
    toasts: Option<Arc<crate::notify::toast::Toasts>>,
    /// ACP agents' sessions (the ACP plan, §4): made at the first ACP message (AX12).
    acp: std::sync::OnceLock<Arc<crate::agents::acp::hub::Hub>>,
}

/// The Windows notification's toasts, with their switch and the desktop's identifier as kept.
fn os_toasts(manager: &Arc<SessionManager>, config: &ServerConfig) -> Option<Arc<crate::notify::toast::Toasts>> {
    let store = Arc::clone(manager.store()?);
    let os: Arc<dyn crate::notify::toast::Os> = match &config.toast_os {
        Some(os) => Arc::clone(os),
        #[cfg(windows)]
        None => Arc::new(crate::notify::win_toast::WinOs { desktop: config.start_menu.as_ref().map(|(_, exe)| exe.clone()).or_else(crate::notify::shortcut::desktop_exe) }),
        #[cfg(not(windows))]
        None => return None,
    };
    let (on, id) = store.exec(|db| Ok((records::os_notify_on(db)?, records::os_notify_app_id(db)?))).map_err(|e| eprintln!("Windows notifications could not load their setting ({e:#}); they stay off")).ok()?;
    let toasts = crate::notify::toast::Toasts::new(Arc::clone(manager) as Arc<dyn crate::notify::Host>, Some(store), os);
    toasts.set_app_id(id);
    toasts.set_on(on);
    Some(toasts)
}

/// The binders' hub (their plan, Task 4), told by the manager when a session starts or is removed,
/// weakly, so it goes with the server.
/// One `project_creates` row (migration 0027): a New project create, its outcome's word.
fn record_create(store: &Arc<crate::state::Store>, path: &str, git: bool, files: usize, outcome: &str) {
    let (path, outcome) = (path.to_owned(), outcome.to_owned());
    store.submit(move |db| {
        let at = db.now_ms();
        let r = db.conn().execute("INSERT INTO project_creates (at, path, git, files, outcome) VALUES (?1, ?2, ?3, ?4, ?5)", rusqlite::params![at, path, git, files as i64, outcome]);
        let r = r.and_then(|_| db.conn().execute("DELETE FROM project_creates WHERE id <= (SELECT max(id) FROM project_creates) - 500", []));
        if let Err(e) = r {
            eprintln!("state.db: could not record a New project create: {e}");
        }
    });
}

fn binders_hub(manager: &Arc<SessionManager>, repos: &Arc<crate::repo::watch::RepoHub>) -> Option<Arc<crate::binders::hub::Hub>> {
    let store = Arc::clone(manager.store()?);
    let m = Arc::downgrade(manager);
    let hub = crate::binders::hub::Hub::new(store, Arc::new(move || m.upgrade().map(|m| m.list_with_restored()).unwrap_or_default()));
    let h = Arc::downgrade(&hub);
    manager.binders_on(Arc::new(move || {
        if let Some(h) = h.upgrade() {
            h.sessions_changed();
        }
    }));
    // A repository's worktrees changed (the repo watcher's `worktrees\` entries): read again.
    let h = Arc::downgrade(&hub);
    repos.on_worktrees(Arc::new(move |common: &std::path::Path| {
        if let Some(h) = h.upgrade() {
            h.worktrees_notice(common);
        }
    }));
    Some(hub)
}

/// The repo hub, its status leaving Claude Code's worktrees out where the user said no to the
/// ignore rule.
fn repo_hub(manager: &Arc<SessionManager>) -> Arc<crate::repo::watch::RepoHub> {
    let weak = Arc::downgrade(manager);
    let hub = Arc::new(crate::repo::watch::RepoHub::new(Arc::new(move |root: &std::path::Path| weak.upgrade().is_some_and(|m| m.worktrees_unignored(root)))));
    // The Spy's edit calls ask the repo watcher for a status of their worktree (repo safety §7,
    // step 4): weakly, so the hub goes with the server.
    let repos = Arc::downgrade(&hub);
    manager.spy_on_edit(Arc::new(move |path: &str| {
        if let Some(r) = repos.upgrade() {
            r.touched(std::path::Path::new(path));
        }
    }));
    // The build and test runs the Spy saw (its plan, Task 11): in each state, and sent again when
    // one starts or ends.
    hub.use_checks(Arc::clone(manager.checks()));
    let repos = Arc::downgrade(&hub);
    manager.checks().on_change(Arc::new(move |root: &std::path::Path| {
        if let Some(r) = repos.upgrade() {
            r.checks_changed(root);
        }
    }));
    // Each status tells the collision radar which files are clean again (its plan, CR2).
    let radar = Arc::downgrade(manager.radar());
    hub.on_status(Arc::new(move |root: &std::path::Path, common: &std::path::Path, started: u64, out: Option<&str>| {
        if let Some(r) = radar.upgrade() {
            r.status(&root.to_string_lossy(), &common.to_string_lossy(), started, out);
        }
    }));
    // And each worktree file's change, for the disk changes no edit call explains (L2).
    let radar = Arc::downgrade(manager.radar());
    hub.on_path(Arc::new(move |root: &std::path::Path, rel: &str| {
        if let Some(r) = radar.upgrade() {
            r.disk_changed(&root.to_string_lossy(), rel);
        }
    }));
    // A collided file changed with no edit call to explain it: its worktree's status soon, storm
    // or not (X3: the banner clears once a status shows the file clean).
    let repos = Arc::downgrade(&hub);
    manager.radar().on_prompt(Arc::new(move |root: &str| {
        if let Some(r) = repos.upgrade() {
            r.prompt(std::path::Path::new(root));
        }
    }));
    hub
}

/// The project folder `project`'s place in lead tab `id`'s own worktree (`claude --worktree`), from
/// what the session manager knows of the tab: its start folder, its worktree's name and the folder
/// its link names (`cos::roots::worktree_root`). None: the tab works in no worktree of the
/// project's repository.
fn lead_root(manager: &SessionManager, project: &std::path::Path, id: SessionId) -> Option<std::path::PathBuf> {
    let info = manager.list_with_restored().into_iter().find(|s| s.session_id == id)?;
    let link = manager.run_tabs().into_iter().find(|t| t.id == id).and_then(|t| t.folder);
    crate::cos::roots::worktree_root(project, info.cwd.as_deref().map(std::path::Path::new), link.as_deref().map(std::path::Path::new), info.worktree.as_ref().map(|w| w.name.as_str()))
}

/// The Chief of Staff's hub (its plan, §5): a lead's tab state from the session manager, weakly.
fn cos_hub(manager: &Arc<SessionManager>) -> Arc<crate::cos::watch::CosHub> {
    use crate::cos::reports::TabState;
    let hub = crate::cos::watch::CosHub::new(manager.store().cloned(), Arc::new(crate::cos::Git));
    // A lead in its own worktree: the plan and the folder are read there (the E2E fixes, B2).
    let m = Arc::downgrade(manager);
    hub.use_roots(Arc::new(move |project, leads| {
        let m = m.upgrade()?;
        leads.iter().find_map(|l| lead_root(&m, project, l.session_id))
    }));
    // A lead's worktree known only once Claude links it (E2E run 3): looked up again then.
    let (c, m) = (Arc::downgrade(&hub), Arc::downgrade(manager));
    manager.on_link(Arc::new(move |id| {
        if let Some(c) = c.upgrade() {
            // Its conversation is its goal's from now on: a Resume of it in another tab leads too.
            let conv = m.upgrade().and_then(|m| m.link_of(id)).and_then(|l| l.conversation_id);
            if let Some(conv) = &conv {
                c.lead_linked(id, conv);
            }
            c.lead_moved(id, conv.as_deref());
        }
    }));
    let m = Arc::downgrade(manager);
    hub.use_tabs(Arc::new(move || {
        let Some(m) = m.upgrade() else { return Vec::new() };
        m.run_tabs()
            .into_iter()
            .map(|t| {
                let s = match (t.alive, t.phase) {
                    (false, _) => TabState::Ended,
                    (true, Some(crate::agents::Phase::Working)) => TabState::Working,
                    (true, _) => TabState::Idle,
                };
                (t.id, s)
            })
            .collect()
    }));
    // Both reviews read whole: the playbook runner's `reviews_read` fact (its preset, §2.8).
    let runs = Arc::downgrade(manager.runs());
    hub.on_reviews(Arc::new(move |key: &str, at: u64| {
        if let Some(r) = runs.upgrade() {
            r.reviews_read(key, at);
        }
    }));
    hub
}

/// An agent-files write, `write`, that tells `runs` the project whose team it approved (its
/// `team_approved` fact), once written.
fn team_approved(
    runs: &Arc<crate::playbooks::hub::RunHub>,
    write: impl FnOnce(&Arc<crate::state::Store>, &mut Option<String>) -> Result<Vec<ServerMsg>> + Send + 'static,
) -> impl FnOnce(&Arc<crate::state::Store>, &std::collections::HashMap<String, u32>) -> Result<Vec<ServerMsg>> + Send + 'static {
    let runs = Arc::clone(runs);
    move |store, _| {
        let mut approved = None;
        let replies = write(store, &mut approved)?;
        if let Some(project) = approved {
            runs.team_approved(&crate::plan_watch::key_of(&project), crate::agents::clock::now_ms());
        }
        Ok(replies)
    }
}

/// The review marks' hub (the review cards plan, Task 5): a Spy change of a reviewed session is
/// checked against its checkpoint, weakly, so the hub goes with the server.
fn review_hub(manager: &Arc<SessionManager>) -> Arc<crate::review::marks::Hub> {
    let hub = Arc::new(crate::review::marks::Hub::default());
    let (m, h) = (Arc::downgrade(manager), Arc::downgrade(&hub));
    manager.spy_on_change(Arc::new(move |id| {
        if let (Some(m), Some(h)) = (m.upgrade(), h.upgrade()) {
            crate::review::spy_changed(&m, &h, id);
        }
    }));
    hub
}

/// The timeline's hub (the review cards plan, §2.5 and §4): told the turn ends and the frames
/// stored by the manager, and each worktree's changed status by the repo watcher, weakly, so it goes
/// with the server.
fn timeline_hub(manager: &Arc<SessionManager>, repos: &Arc<crate::repo::watch::RepoHub>, cos: &Arc<crate::cos::watch::CosHub>) -> Arc<crate::timeline::hub::Hub> {
    use crate::timeline::hub::{Host, Hub, RealGit, Timing};
    let host: Arc<dyn Host> = Arc::clone(manager) as Arc<dyn Host>;
    let hub = Arc::new(Hub::new(Arc::downgrade(&host), Arc::new(RealGit), Timing::default()));
    let h = Arc::downgrade(&hub);
    manager.timeline_on(Arc::new(move |note| {
        if let Some(h) = h.upgrade() {
            h.note(note);
        }
    }));
    let h = Arc::downgrade(&hub);
    // The Chief of Staff's pack freshness follows a worktree's HEAD too (its plan, §2.5a), weakly.
    let c = Arc::downgrade(cos);
    repos.on_change(Arc::new(move |root: &std::path::Path, state: &kaava_ipc::RepoState| {
        if let Some(h) = h.upgrade() {
            h.repo_changed(root, state);
        }
        if let Some(c) = c.upgrade() {
            c.repo_changed(root);
        }
    }));
    hub
}

/// [`serve_with`] the default [`ServerConfig`].
pub async fn serve(listener: TcpListener, token: Arc<str>, manager: Arc<SessionManager>, shutdown: Arc<Notify>) -> Result<()> {
    serve_with(listener, token, manager, shutdown, ServerConfig::default()).await
}

/// Accepts clients until `shutdown` is notified (by the caller, or a client's `shutdown`). Then it
/// closes the listener, refuses new spawns, waits up to [`SPAWN_DRAIN`] for those under way, ends
/// all sessions ([`SessionManager::kill_all`]) and returns. `listener` must be bound to a loopback address.
pub async fn serve_with(
    listener: TcpListener,
    token: Arc<str>,
    manager: Arc<SessionManager>,
    shutdown: Arc<Notify>,
    config: ServerConfig,
) -> Result<()> {
    check_loopback(match config.checked_addr {
        Some(addr) => addr,
        None => listener.local_addr()?,
    })?;
    let unauthenticated = Arc::new(Semaphore::new(config.max_unauthenticated));
    // The host every session of this process gets (`main` has already loaded it).
    let mut features = features(crate::dll_search::load_conpty().ok(), manager.store().is_some());
    // The quota forecaster (its plan, Task 5): only while its service runs.
    if manager.usage().is_some() {
        features.push(kaava_ipc::FEATURE_USAGE.into());
    }
    let repos = repo_hub(&manager);
    let reviews = review_hub(&manager);
    let cos = cos_hub(&manager);
    // A Chief of Staff lead's review reads its worktree branch (E2E run 3): the watch names the leads.
    let c = Arc::downgrade(&cos);
    reviews.use_leads(Arc::new(move |id, conv| c.upgrade().is_some_and(|c| c.is_lead(id, conv))));
    let timeline = timeline_hub(&manager, &repos, &cos);
    let plans = crate::plan_watch::PlanHub::new(manager.store().cloned(), Arc::new(crate::plan_watch::Git));
    // The playbook runner's `tasks:` condition (the controller plan, M2.2): each plan read, weakly.
    let runs = Arc::downgrade(manager.runs());
    plans.on_plan(Arc::new(move |key: &str, msg: &ServerMsg| {
        if let Some(r) = runs.upgrade() {
            r.plan(key, msg);
        }
    }));
    // Agent teams (the controller plan, M3.1): Claude's folder and the linked tabs, asked at each read.
    let teams = {
        let m = Arc::downgrade(&manager);
        crate::agents::claude::teams::TeamsHub::new(
            Arc::new(|| crate::agents::claude::claude_dir(None)),
            Arc::new(move || m.upgrade().map(|m| m.agent_sessions().into_iter().filter_map(|id| Some((id, m.link_of(id)?.conversation_id?))).collect()).unwrap_or_default()),
        )
    };
    let binders = binders_hub(&manager, &repos);
    if let (Some(hook), Some(hub)) = (&config.binders_hub, &binders) {
        *hook.lock().unwrap() = Some(Arc::clone(hub));
    }
    // New project (docs/plans/2026-11-29-new-project.md): the new folder becomes a binder, so only
    // with them (and `state.db`, where each create is recorded).
    if binders.is_some() {
        features.push(kaava_ipc::FEATURE_PROJECT_CREATE.into());
    }
    // Push channels (the phone companion plan, Part 1; the trigger feed is in `features`).
    let push = match manager.store() {
        Some(store) => crate::notify::Push::start(Arc::clone(store), Arc::clone(&manager) as Arc<dyn crate::notify::Host>).await.map_err(|e| eprintln!("push channels could not load their settings ({e:#}); they stay off")).ok(),
        None => None,
    };
    if push.is_some() {
        features.push(kaava_ipc::FEATURE_PUSH.into());
    }
    // Start from phone (phone_start.rs): its setting and the binders live in `state.db`.
    if manager.store().is_some() {
        features.push(kaava_ipc::FEATURE_PHONE_START.into());
    }
    // The phone companion's bridge: started now only if Phone was left on (off: nothing at all).
    // Pairing (phone_pair.rs) hears what it says over its pipes, and keeps the devices in state.db.
    let (bridge_events, events_rx) = tokio::sync::mpsc::unbounded_channel();
    let bridge = Arc::new(crate::bridge_host::BridgeHost::with_events(config.bridge.clone(), bridge_events));
    let pairing = manager.store().map(|store| crate::phone_pair::Hub::start(Arc::clone(store), Arc::clone(&bridge), config.bridge.as_ref().map(|b| b.state_dir.clone()), events_rx));
    if pairing.is_some() {
        features.push(kaava_ipc::FEATURE_PHONE_PAIR.into());
        // The Tailscale check (Task 7), asked of the bridge through the same hub.
        features.push(kaava_ipc::FEATURE_PHONE_SERVE.into());
    }
    let phone_on = manager.store().is_some_and(|store| store.exec(|db| records::load_state(db, "")).is_ok_and(|s| s.settings.get("phone").is_some_and(|v| v == "on")));
    let kept_pin = manager.store().and_then(|store| store.exec(records::phone_pin).ok().flatten());
    let pin_tries = manager.store().and_then(|store| store.exec(records::phone_pin_tries).ok()).unwrap_or_default();
    // Kaava Remote: off unless the user turned it on.
    manager.set_phone_remote(manager.store().is_some_and(|store| store.exec(|db| records::load_state(db, "")).is_ok_and(|s| s.settings.get(kaava_ipc::PHONE_REMOTE_SETTING).is_some_and(|v| v == "on"))));
    // The hook feed (M8): its intake listens while `agent_hooks` is on (or KAAVA_HOOKS=1, a test's
    // switch).
    let hooks_on = std::env::var_os("KAAVA_HOOKS").is_some_and(|v| v == "1")
        || manager.store().is_some_and(|store| store.exec(|db| records::load_state(db, "")).is_ok_and(|s| s.settings.get(kaava_ipc::hooks::HOOKS_SETTING).is_some_and(|v| v == "on")));
    if hooks_on {
        manager.hooks().set_on(true);
    }
    // Missions' titles from the model: on unless the user turned them off (KAAVA_MISSION_TITLES=0,
    // a test's switch).
    let titles_off = std::env::var_os("KAAVA_MISSION_TITLES").is_some_and(|v| v == "0")
        || manager.store().is_some_and(|store| store.exec(|db| records::load_state(db, "")).is_ok_and(|s| s.settings.get(kaava_ipc::missions::TITLES_SETTING).is_some_and(|v| v == "off")));
    manager.hooks().missions().set_titles(!titles_off);
    if phone_on {
        bridge.set_on(true);
    }
    // Web Push to the installed phone app (Task 10): off (no client, no sink) unless Phone is on
    // and a device has a subscription.
    let phone_push = match (manager.store(), &pairing) {
        (Some(store), Some(pairing)) => match crate::phone_push::Hub::start(Arc::clone(store), Arc::clone(&manager) as Arc<dyn crate::notify::Host>, phone_on).await {
            Ok(h) => {
                pairing.set_push(Arc::clone(&h));
                Some(h)
            }
            Err(e) => {
                eprintln!("web push could not load its subscriptions ({e:#}); it stays off");
                None
            }
        },
        _ => None,
    };
    if phone_push.is_some() {
        features.push(kaava_ipc::FEATURE_PHONE_PUSH.into());
    }
    // The Windows notification (the review cards plan, Task 9): off (no sink) unless `os_notify` is on.
    let toasts = os_toasts(&manager, &config);
    if toasts.is_some() {
        features.push(kaava_ipc::FEATURE_OS_NOTIFY.into());
    }
    // Change requests and mockups (their plan, §5): the inbox, the image reads and Capture, with
    // `state.db` (their rows are there); listed once built.
    let mockups = manager.store().and_then(|store| match crate::mockups::Hub::new(Arc::clone(store)) {
        Ok(hub) => Some(hub),
        Err(e) => {
            eprintln!("the inbox is off: {e:#}");
            None
        }
    });
    if let Some(m) = &mockups {
        cos.use_mockups(Arc::clone(m));
        features.push(kaava_ipc::FEATURE_MOCKUPS.into());
    }
    let desk = crate::desk::Desk::default();
    desk.pin.lock().unwrap().load(kept_pin, pin_tries);
    desk.log.lock().unwrap().load(manager.store().and_then(|store| store.exec(crate::phone_log::load).ok()).unwrap_or_default());
    // A supervisor killed as it made a task's copy left it half made.
    if manager.store().is_some() {
        let manager = Arc::clone(&manager);
        tokio::task::spawn_blocking(move || {
            if let Ok(d) = data_dir(&manager) {
                crate::task_copy::clean(&d);
                crate::photos::clean(&d, std::time::SystemTime::now());
            }
        });
    }
    let shared = Arc::new(Shared { token, manager, shutdown, spawns: Arc::default(), config, features, repos, reviews, timeline, plans, cos, mockups, teams, binders, push, trigger_watch: std::sync::Mutex::default(), bridge, pairing, phone_push, starts: crate::phone_start::Hub::default(), keys: Arc::default(), desk, toasts, acp: std::sync::OnceLock::new() });
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let stream = match accepted {
                    Ok((stream, _)) => stream,
                    // Per-connection failures (e.g. a client that reset before we accepted) must
                    // not stop the supervisor.
                    Err(e) => {
                        eprintln!("accept failed: {e}");
                        tokio::time::sleep(ACCEPT_ERROR_PAUSE).await;
                        continue;
                    }
                };
                // Past the limit, a new client is dropped unanswered rather than queued.
                let Ok(permit) = Arc::clone(&unauthenticated).try_acquire_owned() else { continue };
                let _ = stream.set_nodelay(true); // keystroke echoes go out at once
                // What the kernel holds for a slow client is ahead of everything still in the
                // backlog, the visible session's output included; keep it small.
                let _ = socket2::SockRef::from(&stream).set_send_buffer_size(SEND_BUFFER);
                let shared = Arc::clone(&shared);
                tokio::spawn(async move {
                    if let Err(e) = handle_conn(stream, permit, shared).await {
                        eprintln!("connection error: {e:#}");
                    }
                });
            }
            _ = shared.shutdown.notified() => break,
        }
    }
    // Stop accepting first: closing sessions can take seconds, and meanwhile the endpoint must
    // not read as live (a launcher would hand out a supervisor that is going away).
    drop(listener);
    // The bridge goes with the supervisor (its connections may keep `shared` a while longer).
    shared.bridge.set_on(false);
    shared.cos.stop();
    let _ = tokio::time::timeout(SPAWN_DRAIN, shared.spawns.close_and_wait()).await;
    // ACP agents: every open permission request answered `cancelled` (the spec's internal
    // cancellation), and each agent stopped.
    if let Some(acp) = shared.acp.get().cloned() {
        let _ = tokio::task::spawn_blocking(move || acp.shutdown()).await;
    }
    // Blocks for up to the close grace period: not on a runtime worker.
    let m = Arc::clone(&shared.manager);
    tokio::task::spawn_blocking(move || m.kill_all()).await?;
    Ok(())
}

async fn handle_conn(stream: TcpStream, permit: OwnedSemaphorePermit, shared: Arc<Shared>) -> Result<()> {
    // Its two ends: a desktop's process is the one at the other end (the Windows notification's
    // "not while Kaava is in the foreground"), looked up only when a toast is due.
    let ends = stream.peer_addr().ok().zip(stream.local_addr().ok());
    let ws_config = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE_BYTES)).max_frame_size(Some(MAX_MESSAGE_BYTES));
    let hello = async {
        let ws = accept_hdr_async_with_config(stream, check_origin, Some(ws_config)).await?;
        let (sink, mut source) = ws.split();
        // The first frame must be a text `hello` with the exact token; anything else is refused
        // before any other message is looked at.
        // `Some(role)`: authenticated, as that role (`None`: an ordinary client).
        let authed = match source.next().await {
            Some(Ok(Message::Text(t))) => match serde_json::from_str::<ClientMsg>(t.as_str()) {
                Ok(ClientMsg::Hello { token: got, role }) if token_matches(&got, &shared.token) => Some(role),
                _ => None,
            },
            _ => None,
        };
        anyhow::Ok((sink, source, authed))
    };
    let Ok(handshake) = tokio::time::timeout(shared.config.hello_timeout, hello).await else {
        return Ok(()); // silent client: drop it
    };
    drop(permit);
    let (mut sink, mut source, authed) = handshake?;
    // The right token, from a process a sandbox holds back (peer.rs): as the wrong one.
    let authed = authed.filter(|_| !ends.is_some_and(|(peer, local)| crate::peer::held_back(peer, local)));
    let Some(role) = authed else {
        let _ = sink.send(text(&ServerMsg::Error { message: "unauthorized".into() })).await;
        let _ = sink.close().await;
        return Ok(());
    };
    let (overrun_tx, mut overrun_rx) = unbounded_channel();
    let config = &shared.config;
    let backlog = Arc::new(
        Backlog::with_reports(config.max_queued_output, config.resync_below, overrun_tx).max_age(config.max_queue_age).linger(config.hidden_linger),
    );
    // Before the welcome: a test that has its welcome finds its backlog there.
    if let Some(hook) = &shared.config.backlogs {
        hook.lock().unwrap().push(Arc::clone(&backlog));
    }
    let welcome = ServerMsg::Welcome { supervisor_version: env!("CARGO_PKG_VERSION").into(), features: shared.features.clone() };
    sink.send(text(&welcome)).await?;
    // Single writer task: it alone sends, what the backlog holds, in the backlog's order.
    let writer = tokio::spawn(write_loop(Arc::clone(&backlog), sink));
    let (prepared_tx, mut prepared_rx) = unbounded_channel();
    let mut conn = Conn { shared, backlog, attached: HashMap::new(), resync: VecDeque::new(), watching: false, state_client: false, watching_links: false, watching_hooks: false, watching_missions: false, watching_cards: false, watching_spy: false, watching_reviews: false, watching_collisions: false, watching_usage: false, preparing: HashMap::new(), prepared_tx, client: None, role, ends, reads_acp: false, in_order: InOrder::default(), device: None, let_in: false, seeing: Arc::default() };
    let mut check = tokio::time::interval(conn.shared.config.resync_check_every);
    check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            frame = source.next() => {
                let t = match frame {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => continue,
                };
                let mut spawn = false;
                let result = match serde_json::from_str::<ClientMsg>(t.as_str()) {
                    // The role's allow-list first (the phone companion plan, §2.9): a refusal does nothing.
                    Ok(m) => {
                        // A request's spawn is handled as sent alone; its answer carries the id.
                        let (req, key, m) = match conn.role_allows(&m).map(|()| m) {
                            Ok(ClientMsg::Request { req, key, msg }) => (Some(req), key, Ok(*msg)),
                            other => (None, None, other),
                        };
                        match m {
                            Ok(ClientMsg::Request { .. }) => Err(anyhow!("a request inside a request")),
                            // Kaava Remote's PIN: a locked phone is answered nothing else.
                            Ok(m) if conn.locked(&m) => Ok(()),
                            Ok(m) => {
                                spawn = spawns(&m);
                                conn.in_order.req = req.filter(|_| spawn || matches!(m, ClientMsg::ResumeAgent { .. }));
                                match conn.role_allows(&m).and_then(|()| conn.keyed(key)) {
                                    Ok(true) => conn.handle(m),
                                    // Asked before: answered as that one is.
                                    Ok(false) => Ok(()),
                                    Err(e) => Err(e),
                                }
                            }
                            Err(e) => Err(e),
                        }
                    }
                    Err(e) => Err(anyhow!("bad message: {e}")),
                };
                if let Err(e) = result {
                    let error = ServerMsg::Error { message: format!("{e:#}") };
                    // A spawn refused at once is answered in its turn, after the ones still running.
                    if spawn {
                        let (turn, backlog) = (conn.in_order.turn(), Arc::clone(&conn.backlog));
                        tokio::spawn(async move { turn.send(&backlog, [error]).await });
                    } else {
                        conn.in_order.reply().send(&conn.backlog, error);
                    }
                }
                (conn.in_order.req, conn.in_order.key) = (None, None);
            }
            Some(lane) = overrun_rx.recv() => conn.overrun(&lane),
            Some(id) = prepared_rx.recv() => conn.prepared(id),
            () = conn.backlog.below_low_water(), if conn.resync.iter().any(|p| conn.may_resync(p)) => conn.resync_next(),
            _ = check.tick(), if conn.resync.iter().any(|p| !conn.may_resync(p)) => conn.check_quiet(),
        }
    }

    let ids: Vec<_> = conn.attached.keys().copied().collect();
    for id in ids {
        conn.detach(id);
    }
    conn.shared.repos.forget(&conn.backlog);
    conn.shared.timeline.forget(&conn.backlog);
    if let Some(b) = &conn.shared.binders {
        b.forget(&conn.backlog);
    }
    conn.shared.manager.peek_forget(conn.peek_key());
    conn.shared.manager.view_close(conn.peek_key(), None);
    conn.shared.desk.phone(conn.peek_key(), None);
    conn.shared.desk.forget(&conn.backlog);
    // Push channels and the trigger feed: this connection's watches go with it.
    if let Some(p) = &conn.shared.push {
        p.forget(&conn.backlog);
    }
    let gone: Vec<u64> = {
        let mut w = conn.shared.trigger_watch.lock().unwrap();
        let mine = |b: &std::sync::Weak<Backlog>| b.strong_count() == 0 || std::ptr::eq(b.as_ptr(), Arc::as_ptr(&conn.backlog));
        let gone = w.iter().filter(|(b, _)| mine(b)).map(|(_, t)| *t).collect();
        w.retain(|(b, _)| !mine(b));
        gone
    };
    for t in gone {
        crate::notify::Host::unwatch_triggers(&*conn.shared.manager, t);
    }
    conn.shared.starts.forget(&conn.backlog);
    if let Some(acp) = conn.shared.acp.get() {
        acp.forget(&conn.backlog);
    }
    // Agent teams: the last watcher gone, its watches stop.
    conn.shared.teams.unwatch(&conn.backlog);
    if let Some(t) = &conn.shared.toasts {
        t.forget(&conn.backlog);
    }
    // Pairing: its watch goes, and an offer it asked for ends (its secret goes with it).
    if let Some(p) = &conn.shared.pairing {
        p.forget(&conn.backlog);
    }
    conn.backlog.finish(); // the writer sends what is left (control messages), then stops
    drop(conn);
    let _ = writer.await;
    Ok(())
}

/// One connection's attachment to a session.
enum Slot {
    Live(Arc<Lane>),
    /// Overrun: waiting for the connection's queue to drain before it is re-attached.
    Resync,
    /// The client does not show it (`pause`): streamed or held by the session (see
    /// [`SessionManager::pause`]).
    Hidden(Arc<Hidden>),
}

/// One authenticated connection, run by its reader loop alone (so attach, detach and resync never
/// race each other).
struct Conn {
    shared: Arc<Shared>,
    backlog: Arc<Backlog>,
    attached: HashMap<SessionId, Slot>,
    /// Overrun sessions, in the order they are resynced.
    resync: VecDeque<Overrun>,
    /// Held while a task's changes are read for this phone (`task_see`).
    seeing: Arc<tokio::sync::Mutex<()>>,
    /// It sent `watch_signals`.
    watching: bool,
    /// It sent `load_state`: its `sessions` lists include restored sessions.
    state_client: bool,
    /// It sent `watch_links`.
    watching_links: bool,
    /// It sent `watch_hooks` (M8).
    watching_hooks: bool,
    watching_missions: bool,
    watching_cards: bool,
    /// `watch_spy` sent on this connection (the Spy plan, Task 4).
    watching_spy: bool,
    /// `watch_reviews` sent on this connection (the review cards plan, Task 5).
    watching_reviews: bool,
    /// It sent `watch_collisions` (the collision radar).
    watching_collisions: bool,
    /// It sent `watch_usage` (the quota forecaster): a later one is answered, not watched again.
    watching_usage: bool,
    /// Restored sessions whose saved screen is being opened off the runtime before they are
    /// attached (`true`: for a `resume`).
    preparing: HashMap<SessionId, bool>,
    /// Where that work says it is done.
    prepared_tx: tokio::sync::mpsc::UnboundedSender<SessionId>,
    /// The client it named in `load_state` (project binders: a reopened binder's tabs are its).
    client: Option<String>,
    /// The role its `hello` said ([`Conn::role_allows`]); `None` for every client but the bridge.
    role: Option<kaava_ipc::Role>,
    /// Its peer's address and ours (the Windows notification's foreground check).
    ends: Option<(SocketAddr, SocketAddr)>,
    /// It said it reads ACP agents (`client_features` with `acp`): `agents` lists them to it.
    reads_acp: bool,
    /// Its spawns' answers, in the order the spawns came ([`InOrder`]).
    in_order: InOrder,
    /// Kaava Remote: the paired phone this is (the bridge says), and whether it is past the PIN.
    device: Option<kaava_ipc::PhoneDevice>,
    let_in: bool,
}

/// The answers to a connection's spawns (`spawn`, `spawn_agent`, `spawn_task`, `spawn_isolated`, `resume_in`,
/// `reopen`), each `spawned` or `error`, go out in the order those messages came, whatever order
/// their work ends in: the client gives each answer to the oldest spawn still owed one (they carry
/// no id to match), so an answer out of order would put one tab's process in another tab (found
/// 2026-12-15: after a restart every project's shell came back in another project). The work
/// itself still runs at once.
/// A spawn sent inside a `request` (FEATURE_SPAWN_REQ) is answered with its id, so the client
/// matches exactly: it waits for no other, and none waits for it (found 2026-12-28: a new terminal
/// stayed empty for up to [`TURN_WAIT`] while a task's copy of a large project was made).
#[derive(Default)]
struct InOrder {
    last: Option<tokio::sync::oneshot::Receiver<()>>,
    /// The `request` id of the spawn being handled now, if it came in one.
    req: Option<u64>,
    /// The key it was asked with.
    key: Option<Arc<Keyed>>,
}

impl InOrder {
    /// The next spawn's place in line.
    fn turn(&mut self) -> Turn {
        let (done, next) = tokio::sync::oneshot::channel();
        if self.req.is_some() {
            return Turn { before: None, done, reply: self.reply() };
        }
        Turn { before: self.last.replace(next), done, reply: self.reply() }
    }

    /// Where the answer of what is handled now goes.
    fn reply(&self) -> Reply {
        Reply { req: self.req, key: self.key.clone() }
    }
}

/// The longest an answer waits for the one before it: a start that never ends (a hung
/// `spawn_blocking`) holds the answers after it back no longer than this, then they go anyway.
const TURN_WAIT: Duration = Duration::from_secs(30);

/// One spawn's place: its answer waits for the one before it (at most [`TURN_WAIT`]).
struct Turn {
    before: Option<tokio::sync::oneshot::Receiver<()>>,
    done: tokio::sync::oneshot::Sender<()>,
    reply: Reply,
}

/// How a message is answered.
struct Reply {
    /// Its `request` id: its answer goes as `answer`.
    req: Option<u64>,
    key: Option<Arc<Keyed>>,
}

impl Reply {
    fn send(&self, backlog: &Backlog, m: ServerMsg) {
        self.send_all(backlog, vec![m]);
    }

    /// All that answers it, at once: a task's start has two, and one asked again is told both.
    fn send_all(&self, backlog: &Backlog, msgs: Vec<ServerMsg>) {
        if let Some(k) = &self.key {
            k.told(&msgs);
        }
        for m in msgs {
            backlog.send(answer(self.req, m));
        }
    }
}

/// The starts asked with a key (FEATURE_SPAWN_KEY), of every connection. A client whose connection
/// broke before the answer came can't know whether its start ran: it asks again with the same key,
/// which starts nothing and is answered as the first is (found 2026-12-29: a second agent ran unseen).
#[derive(Default)]
struct SpawnKeys(std::sync::Mutex<VecDeque<(String, Start)>>);

/// The answers kept: a client asks again within seconds, so the oldest is long not needed.
const KEYS_KEPT: usize = 256;

enum Start {
    /// Who else waits for its answer, and by which `req`.
    Running(Vec<(std::sync::Weak<Backlog>, u64)>),
    Done(Vec<ServerMsg>),
}

impl SpawnKeys {
    /// `None`: `key` is known; request `req` of `backlog` is answered as the first is, now or once it is.
    fn begin(self: &Arc<Self>, key: String, backlog: &Arc<Backlog>, req: u64) -> Option<Arc<Keyed>> {
        let mut all = self.0.lock().unwrap();
        match all.iter_mut().find(|(k, _)| *k == key) {
            Some((_, Start::Running(waiting))) => waiting.push((Arc::downgrade(backlog), req)),
            Some((_, Start::Done(msgs))) => msgs.iter().for_each(|m| _ = backlog.send(answer(Some(req), m.clone()))),
            None => {
                // Never one still running: it would be started again.
                if all.len() >= KEYS_KEPT
                    && let Some(oldest) = all.iter().position(|(_, s)| matches!(s, Start::Done(_)))
                {
                    all.remove(oldest);
                }
                all.push_back((key.clone(), Start::Running(Vec::new())));
                return Some(Arc::new(Keyed { key, keys: Arc::clone(self) }));
            }
        }
        None
    }

    fn done(&self, key: &str, msgs: &[ServerMsg]) {
        let mut all = self.0.lock().unwrap();
        let Some((_, s @ Start::Running(_))) = all.iter_mut().find(|(k, _)| k == key) else { return };
        let Start::Running(waiting) = std::mem::replace(s, Start::Done(msgs.to_vec())) else { return };
        for (b, req) in waiting {
            if let Some(b) = b.upgrade() {
                msgs.iter().for_each(|m| _ = b.send(answer(Some(req), m.clone())));
            }
        }
    }
}

/// A start with a key, being done. Gone without an answer (its work died), those who wait are told.
struct Keyed {
    key: String,
    keys: Arc<SpawnKeys>,
}

impl Keyed {
    fn told(&self, msgs: &[ServerMsg]) {
        if msgs.iter().any(is_answer) {
            self.keys.done(&self.key, msgs);
        }
    }
}

impl Drop for Keyed {
    fn drop(&mut self) {
        self.told(&[ServerMsg::Error { message: "the start ended without an answer".into() }]);
    }
}

impl Turn {
    /// Sends `msgs` once every earlier answer went; then the next may go (also if this one is
    /// dropped unsent: its own `error` then comes from the reader, in a later turn).
    async fn send(self, backlog: &Backlog, msgs: impl IntoIterator<Item = ServerMsg>) {
        if let Some(before) = self.before {
            let _ = tokio::time::timeout(TURN_WAIT, before).await;
        }
        self.reply.send_all(backlog, msgs.into_iter().collect());
        let _ = self.done.send(());
    }
}

/// Whether `m` is what a start is answered with.
fn is_answer(m: &ServerMsg) -> bool {
    matches!(m, ServerMsg::Spawned { .. } | ServerMsg::Error { .. } | ServerMsg::Resumed { .. } | ServerMsg::ResumeRefused { .. })
}

/// `m` as the answer to request `req` ([`is_answer`]), else as it is.
fn answer(req: Option<u64>, m: ServerMsg) -> ServerMsg {
    match req {
        Some(req) if is_answer(&m) => ServerMsg::Answer { req, msg: Box::new(m) },
        _ => m,
    }
}

/// A message answered by `spawned` (or `error`) in its turn ([`InOrder`]).
fn spawns(msg: &ClientMsg) -> bool {
    matches!(msg, ClientMsg::Spawn { .. } | ClientMsg::SpawnAgent { .. } | ClientMsg::SpawnReview { .. } | ClientMsg::SpawnTask { .. } | ClientMsg::SpawnIsolated { .. } | ClientMsg::ResumeIn { .. } | ClientMsg::Reopen { .. })
}

/// A session waiting to be resynced.
struct Overrun {
    id: SessionId,
    /// Its output so far, at the last check (or the overrun), and when that was.
    seen: u64,
    at: tokio::time::Instant,
    /// It wrote little over a whole check period.
    quiet: bool,
}

impl Overrun {
    fn new(id: SessionId, seen: u64, at: tokio::time::Instant) -> Self {
        Self { id, seen, at, quiet: false }
    }

    /// Looks at its output so far (`None`: the session is gone). Judged only over at least a
    /// whole [`RESYNC_CHECK`]: right after an overrun even a flood has written almost nothing.
    fn check(&mut self, produced: Option<u64>, now: tokio::time::Instant) {
        let Some(produced) = produced else {
            self.quiet = true; // gone: resyncing it reports its end
            return;
        };
        let elapsed = now.saturating_duration_since(self.at);
        if elapsed < RESYNC_CHECK {
            return;
        }
        let allowed = RESYNC_QUIET_BYTES as f64 * elapsed.as_secs_f64() / RESYNC_CHECK.as_secs_f64();
        self.quiet = (produced - self.seen) as f64 <= allowed;
        (self.seen, self.at) = (produced, now);
    }
}

impl Conn {
    /// Notes the key of the request handled now: `false` if it is known, and so nothing is to be done.
    /// Only a start's counts.
    fn keyed(&mut self, key: Option<String>) -> Result<bool> {
        let (Some(key), Some(req)) = (key, self.in_order.req) else { return Ok(true) };
        anyhow::ensure!(!key.is_empty() && key.len() <= kaava_ipc::MAX_SPAWN_KEY && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'), "a start's key is 1 to {} letters, digits and -", kaava_ipc::MAX_SPAWN_KEY);
        self.in_order.key = self.shared.keys.begin(key, &self.backlog, req);
        Ok(self.in_order.key.is_some())
    }

    /// Saves the wrong tries at the PIN, if they changed: before their answer, so ending the supervisor
    /// gives none back. They count in memory either way.
    fn save_tries(&self) {
        if self.shared.desk.tries_unsaved()
            && let Some(store) = self.shared.manager.store()
        {
            let shared = Arc::clone(&self.shared);
            log_failure("the PIN's tries", store.exec(move |db| records::set_phone_pin_tries(db, &shared.desk.pin.lock().unwrap().wrong())));
        }
    }

    /// Sets the PIN to `pin`, or removes it. A phone says the one there is (`old`): it may be in another's
    /// hand. In force once it is saved, else the old one stays, in memory as on disk (found 2026-12-29).
    fn change_pin(&self, pin: Option<&str>, old: Option<&str>) -> std::result::Result<(), kaava_ipc::PinRefusal> {
        use kaava_ipc::PinRefusal;
        let desk = &self.shared.desk;
        let _one = desk.pin_change.lock().unwrap_or_else(|e| e.into_inner());
        let device = self.device.as_ref().map_or("", |d| d.id.as_str());
        let kept = crate::desk::hashed(pin).map_err(|_| PinRefusal::Bad)?;
        if self.role.is_some() && desk.pin.lock().unwrap().is_set() {
            let right = old.is_some_and(|old| desk.right(device, old, &crate::desk::hash));
            self.save_tries();
            if !right {
                return Err(PinRefusal::Wrong);
            }
        }
        let save = kept.clone();
        self.store().and_then(|s| s.exec(move |db| records::set_phone_pin(db, save))).map_err(|e| {
            eprintln!("the phone's PIN was not saved: {e:#}");
            PinRefusal::NotSaved
        })?;
        let mut p = desk.pin.lock().unwrap();
        p.put(kept);
        if self.device.is_some() {
            p.heard(device, std::time::Instant::now());
        }
        Ok(())
    }

    /// Whether Kaava Remote's PIN holds back `m`: a phone not past it is told so, and nothing is done
    /// or answered but its saying it. Also notes that a phone past it is there.
    fn locked(&mut self, m: &ClientMsg) -> bool {
        let Some(d) = self.device.as_ref().filter(|_| self.shared.manager.phone_remote()) else {
            // The bridge says who the phone is first; a phone that got ahead of it is held back too.
            return self.role.is_some() && !matches!(m, ClientMsg::RemoteDevice { .. }) && self.shared.manager.phone_remote() && self.shared.desk.pin.lock().unwrap().is_set();
        };
        let mut pin = self.shared.desk.pin.lock().unwrap();
        // Locked out since (it guessed at the PIN, here or on another connection): out here too.
        self.let_in &= !pin.is_set() || pin.tries(&d.id) > 0;
        if self.let_in {
            pin.heard(&d.id, std::time::Instant::now());
            return false;
        }
        if !pin.is_set() || matches!(m, ClientMsg::RemoteUnlock { .. } | ClientMsg::RemoteDevice { .. }) {
            return false;
        }
        self.backlog.send(ServerMsg::RemoteLocked { tries: pin.tries(&d.id) });
        true
    }

    /// The connection's role's allow-list (the phone companion plan, §2.9; gate PH8): nothing for
    /// an ordinary client. For the bridge, [`kaava_ipc::bridge::rule`] (an exhaustive match: a new
    /// variant is refused until it is listed), then the role's own rules on what it may send: the
    /// desktop's tabs only; Approve only with `seen_to`; a message to one recipient, held, that
    /// is no command; a Build Map plan only for a session's folder. Each action still goes through every check it has for any client after
    /// this. A refusal is `error` [`kaava_ipc::NOT_ALLOWED_FOR_ROLE`], and nothing is done.
    fn role_allows(&self, msg: &ClientMsg) -> Result<()> {
        use kaava_ipc::{NOT_ALLOWED_FOR_ROLE as NO, Rule};
        let Some(kaava_ipc::Role::Bridge) = self.role else { return Ok(()) };
        let why = match (kaava_ipc::bridge::rule(msg), msg) {
            // Missions' titles: only while Kaava Remote is on.
            (Rule::Drive, ClientMsg::WatchMissions) if !self.shared.manager.phone_remote() => "off",
            (Rule::Refused, _) => return Err(anyhow!(NO)),
            (_, ClientMsg::LoadState { client }) if client != kaava_ipc::BRIDGE_STATE_CLIENT => "desktop",
            (_, ClientMsg::ReviewApprove { seen_to: None, .. }) => "seen_to",
            // Start from phone: only with the paired device the bridge names (phone_start.rs).
            (_, ClientMsg::StartSession(kaava_ipc::StartSession { device, .. }) | ClientMsg::ResumeSession(kaava_ipc::ResumeSession { device, .. })) if !device.as_ref().is_some_and(kaava_ipc::PhoneDevice::valid) => "device",
            // Web Push (Task 10): only for the paired device the bridge names.
            (_, ClientMsg::PhonePush(kaava_ipc::PhonePush { device, .. })) if !device.as_ref().is_some_and(kaava_ipc::PhoneDevice::valid) => "device",
            (_, ClientMsg::Compose { to, text, hold, .. }) => match kaava_ipc::bridge::bridge_compose(to, text, *hold) {
                Ok(()) => return Ok(()),
                Err(kaava_ipc::ComposeRefusal::OneRecipient) => "one_recipient",
                Err(kaava_ipc::ComposeRefusal::MustHold) => "must_hold",
                Err(kaava_ipc::ComposeRefusal::Command) => "command",
            },
            // The Build Map's summary (Task 8): a plan only for a folder some session works in, so
            // the phone can't make the PC read the plan file of any folder it names.
            (_, ClientMsg::WatchPlan { path }) if !self.session_folder(path) => "folder",
            // Kaava Remote: each message checks its setting itself, and says `off`.
            (Rule::Read | Rule::Act | Rule::Own | Rule::Drive, _) => return Ok(()),
        };
        Err(anyhow!("{NO}: {why}"))
    }

    /// Whether `path` is (as Windows compares paths) the folder a session the PC has (a restored one
    /// too) works in.
    fn session_folder(&self, path: &str) -> bool {
        let key = crate::plan_watch::key_of(path);
        !key.is_empty() && self.shared.manager.list_with_restored().iter().any(|s| s.cwd.as_deref().is_some_and(|c| crate::plan_watch::key_of(c) == key))
    }

    fn handle(&mut self, msg: ClientMsg) -> Result<()> {
        let manager = &self.shared.manager;
        match msg {
            ClientMsg::Hello { .. } => bail!("already authenticated"),
            // Unwrapped by the reader loop: one here is a request inside a request.
            ClientMsg::Request { .. } => bail!("a request inside a request"),
            // AP-B hook (lane AP-A's A5, `SpawnAgent { agent, profile, cwd, cols, rows }`): its `agent`
            // picks the adapter; its `profile` goes through `choose_profile` and
            // `spawn_spec_profiled` exactly as here, and `spawn_with` takes the `Launch`.
            ClientMsg::Spawn { program, cwd, cols, rows, profile, command } => {
                // A shell profile's command (FEATURE_SHELL_COMMAND): a shell tab's only. A Claude tab
                // always starts by its own path, exactly as typed: a command beside it is refused,
                // never run, and never made a Claude tab's arguments.
                if command.is_some() && program != kaava_ipc::Program::Shell {
                    bail!("a command is for a shell tab only: a Claude tab starts as Claude Code, exactly as typed");
                }
                if let Some(c) = &command {
                    kaava_ipc::shell::check(c).map_err(|r| anyhow!("{r}"))?;
                }
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                // Building the environment and starting the process block for a while; run them off
                // the runtime and keep reading this client's messages (its keystrokes) meanwhile.
                let (manager, backlog, turn) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.turn());
                tokio::spawn(async move {
                    let spawned = tokio::task::spawn_blocking(move || {
                        // Its launch profile (the adapters plan, AP7): the one named, else its
                        // project's default; it changes the environment only.
                        let chosen = manager.choose_profile(profile.as_deref(), cwd.as_deref())?;
                        // A shell profile's program, found in the tab's environment, its arguments one each.
                        if let Some(command) = command {
                            let (spec, keys) = programs::command_spec_profiled(&command, cwd, cols, rows, chosen.as_ref(), &manager.secrets()).map_err(|e| anyhow!(e))?;
                            return manager.spawn_command(spec, crate::profiles::Launch::new(chosen.as_ref(), keys));
                        }
                        // A new Claude tab's project model and effort, over the profile's (env only).
                        let model = if program == kaava_ipc::Program::Claude { manager.project_model_vars(cwd.as_deref()) } else { Vec::new() };
                        let (mut spec, keys) = programs::spawn_spec_profiled(program, cwd, cols, rows, chosen.as_ref(), &manager.secrets()).map_err(|e| anyhow!(e))?;
                        crate::project_model::apply(&mut spec, &model);
                        manager.spawn_with(program, spec, crate::profiles::Launch::new(chosen.as_ref(), keys))
                    })
                    .await;
                    drop(guard);
                    let reply = match spawned {
                        Ok(Ok(session)) => ServerMsg::Spawned { session },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("spawn failed: {e}") },
                    };
                    turn.send(&backlog, [reply]).await;
                });
            }
            // A tab of another agent CLI (the adapters plan, §4): as `spawn`, its program its
            // adapter's (no argument), its profile chosen as a spawn's. With a first message or a model
            // (FEATURE_SPAWN_FIRST), each by the adapter; a Claude tab then has its project's setting, as a
            // `spawn` has, under the model asked for.
            ClientMsg::SpawnAgent { agent, cwd, cols, rows, profile, text, model } => {
                let Some(adapter) = crate::agents::adapter(&agent) else { bail!("no agent {agent:?}") };
                let args = crate::agents::first_args(adapter, text.as_deref(), model.as_deref()).map_err(|e| anyhow!(e))?;
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, turn) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.turn());
                tokio::spawn(async move {
                    let spawned = tokio::task::spawn_blocking(move || {
                        let chosen = manager.choose_profile(profile.as_deref(), cwd.as_deref())?;
                        let project = if !args.is_empty() && adapter.program() == kaava_ipc::Program::Claude { manager.project_model_vars(cwd.as_deref()) } else { Vec::new() };
                        let (mut spec, keys) = programs::agent_spec_profiled(adapter, cwd, cols, rows, chosen.as_ref(), &manager.secrets()).map_err(|e| anyhow!(e))?;
                        spec.args.extend(args);
                        crate::project_model::apply(&mut spec, &project);
                        manager.spawn_agent(adapter, spec, crate::profiles::Launch::new(chosen.as_ref(), keys))
                    })
                    .await;
                    drop(guard);
                    let reply = match spawned {
                        Ok(Ok(session)) => ServerMsg::Spawned { session },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("spawn failed: {e}") },
                    };
                    turn.send(&backlog, [reply]).await;
                });
            }
            // A review by another model: as `spawn_agent`, read-only by its adapter's own flags (the
            // client names none), the question its first message.
            ClientMsg::SpawnReview { agent, cwd, cols, rows, text } => {
                let Some(adapter) = crate::agents::adapter(&agent) else { bail!("no agent {agent:?}") };
                if !kaava_ipc::review_ask_ok(&text) {
                    bail!("the review's question is empty, too long, or not plain text");
                }
                let Some(args) = adapter.review_args(&text) else { bail!("{} can't be held to reading, so it is not asked for a review", adapter.label()) };
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, turn) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.turn());
                tokio::spawn(async move {
                    let spawned = tokio::task::spawn_blocking(move || {
                        let chosen = manager.choose_profile(None, cwd.as_deref())?;
                        let model = if adapter.program() == kaava_ipc::Program::Claude { manager.project_model_vars(cwd.as_deref()) } else { Vec::new() };
                        let (mut spec, keys) = programs::agent_spec_profiled(adapter, cwd, cols, rows, chosen.as_ref(), &manager.secrets()).map_err(|e| anyhow!(e))?;
                        spec.args.extend(args);
                        crate::project_model::apply(&mut spec, &model);
                        manager.spawn_agent(adapter, spec, crate::profiles::Launch::new(chosen.as_ref(), keys))
                    })
                    .await;
                    drop(guard);
                    let reply = match spawned {
                        Ok(Ok(session)) => ServerMsg::Spawned { session },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("spawn failed: {e}") },
                    };
                    turn.send(&backlog, [reply]).await;
                });
            }
            // A task in its own copy (task_copy.rs): the copy, then the agent in it, as `spawn_agent`,
            // the task its first message; its profile and model those of the folder the user is in.
            // The copy goes again if the agent doesn't start.
            ClientMsg::SpawnTask { agent, cwd, cols, rows, text } => {
                let Some(adapter) = crate::agents::adapter(&agent) else { bail!("no agent {agent:?}") };
                if !kaava_ipc::review_ask_ok(&text) {
                    bail!("the task is empty, too long, or not plain text");
                }
                let Some(args) = adapter.task_args(&text) else { bail!("{} takes no first message, so it can't be given a task", adapter.label()) };
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, turn) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.turn());
                tokio::spawn(async move {
                    let spawned = tokio::task::spawn_blocking(move || {
                        let made = crate::task_copy::make(&data_dir(&manager)?, std::path::Path::new(&cwd), &text).map_err(|e| anyhow!(e))?;
                        let start = || {
                            let chosen = manager.choose_profile(None, Some(&cwd))?;
                            let model = if adapter.program() == kaava_ipc::Program::Claude { manager.project_model_vars(Some(&cwd)) } else { Vec::new() };
                            let work = made.work.to_string_lossy().into_owned();
                            let (mut spec, keys) = programs::agent_spec_profiled(adapter, Some(work), cols, rows, chosen.as_ref(), &manager.secrets()).map_err(|e| anyhow!(e))?;
                            spec.args.extend(args);
                            crate::project_model::apply(&mut spec, &model);
                            manager.spawn_agent(adapter, spec, crate::profiles::Launch::new(chosen.as_ref(), keys))
                        };
                        let started: Result<_> = start();
                        if started.is_err() {
                            crate::task_copy::undo(&made);
                        }
                        started.map(|session| (session, made.task))
                    })
                    .await;
                    drop(guard);
                    let msgs = match spawned {
                        Ok(Ok((session, task))) => {
                            let session_id = session.session_id;
                            vec![ServerMsg::Spawned { session }, ServerMsg::TaskStarted { session_id, task }]
                        }
                        Ok(Err(e)) => vec![ServerMsg::Error { message: format!("{e:#}") }],
                        Err(e) => vec![ServerMsg::Error { message: format!("spawn failed: {e}") }],
                    };
                    turn.send(&backlog, msgs).await;
                });
            }
            ClientMsg::TaskLook { copy, diff } => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || {
                    let looked = data_dir(&manager).map_err(|e| crate::task_copy::Not::from(format!("{e:#}"))).and_then(|d| crate::task_copy::look(&d, &copy, diff).map(|c| (d, c)));
                    match looked {
                        Ok((d, changes)) => {
                            backlog.send(ServerMsg::TaskLooked { copy: copy.clone(), changes: Some(Box::new(changes)), why: None, gone: false });
                            let crate::task_copy::Ignored { files, more, unknown } = crate::task_copy::ignored(&d, &copy);
                            backlog.send(ServerMsg::TaskIgnored { copy, files, more, unknown });
                        }
                        Err(n) => _ = backlog.send(ServerMsg::TaskLooked { copy, changes: None, why: Some(n.why), gone: n.gone }),
                    }
                });
            }
            ClientMsg::TaskBring { copy, tree } => self.task_reply(move |manager| {
                let brought = match data_dir(manager) {
                    Ok(d) => crate::task_copy::bring(&d, &copy, &tree),
                    Err(e) => kaava_ipc::TaskBrought::Failed { why: format!("{e:#}") },
                };
                ServerMsg::TaskBrought { copy, brought }
            }),
            ClientMsg::TaskRemove { copy, lose } => self.task_reply(move |manager| {
                let busy = || manager.list().into_iter().filter(|s| s.alive).filter_map(|s| Some((s.title, s.cwd?))).collect();
                let removed = data_dir(manager).map_err(|e| crate::task_copy::Kept { why: format!("{e:#}"), unbrought: false }).and_then(|d| crate::task_copy::remove(&d, &copy, lose, busy));
                match removed {
                    Ok(()) => ServerMsg::TaskRemoved { copy, why: None, unbrought: false },
                    Err(k) => ServerMsg::TaskRemoved { copy, why: Some(k.why), unbrought: k.unbrought },
                }
            }),
            ClientMsg::Work { session_id, since, diff } => self.task_reply(move |manager| {
                let work = data_dir(manager).map_err(|e| format!("{e:#}")).and_then(|d| {
                    let cwd = manager.work_folder(session_id).ok_or("Kaava does not know the folder it works in")?;
                    let work = crate::task_copy::work(&d, &cwd, since.as_deref(), diff)?;
                    manager.masked(session_id, work).ok_or_else(|| "the changes hold a secret Kaava could not take out".to_owned())
                });
                let (work, why) = match work {
                    Ok(w) => (Some(Box::new(w)), None),
                    Err(e) => (None, Some(e)),
                };
                ServerMsg::Work { session_id, since, work, why, tests: manager.last_tests(session_id).map(Box::new) }
            }),
            ClientMsg::Agents => {
                let backlog = Arc::clone(&self.backlog);
                // `installed`: whether each resolves for a new tab now (file checks in the user's
                // fresh environment; no process is started).
                // ACP agents only to a client that said it reads them (AA11: an old desktop sees
                // nothing new).
                let acp = self.reads_acp;
                tokio::task::spawn_blocking(move || {
                    let mut list = crate::agents::wire_list();
                    if acp {
                        list.extend(crate::agents::acp::wire_rows(crate::environment::user_environment().ok().as_ref()));
                    }
                    backlog.send(ServerMsg::Agents { list })
                });
            }
            ClientMsg::SpawnIsolated { cwd, name, cols, rows, profile } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, turn) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.turn());
                tokio::spawn(async move {
                    let spawned = tokio::task::spawn_blocking(move || {
                        // A new Claude tab's own spec (the user's environment, Claude's path), in
                        // the project's folder; `spawn_isolated` adds `--worktree <name>`.
                        let chosen = manager.choose_profile(profile.as_deref(), Some(&cwd))?;
                        let model = manager.project_model_vars(Some(&cwd));
                        let (mut spec, keys) = programs::spawn_spec_profiled(kaava_ipc::Program::Claude, Some(cwd), cols, rows, chosen.as_ref(), &manager.secrets()).map_err(|e| anyhow!(e))?;
                        crate::project_model::apply(&mut spec, &model);
                        manager.spawn_isolated_with(spec, name.as_deref().unwrap_or_default(), crate::profiles::Launch::new(chosen.as_ref(), keys))
                    })
                    .await;
                    drop(guard);
                    let msgs = match spawned {
                        Ok(Ok((session, ask))) => {
                            let mut msgs = vec![ServerMsg::Spawned { session }];
                            msgs.extend(ask.map(|path| ServerMsg::WorktreeIgnore { path }));
                            msgs
                        }
                        Ok(Err(e)) => vec![ServerMsg::Error { message: format!("{e:#}") }],
                        Err(e) => vec![ServerMsg::Error { message: format!("spawn failed: {e}") }],
                    };
                    turn.send(&backlog, msgs).await;
                });
            }
            ClientMsg::IgnoreWorktrees { path, add } => manager.answer_ignore(&path, add)?,
            // Push channels and the trigger feed (the phone companion plan, Part 1): their own block.
            ClientMsg::WatchTriggers => self.watch_triggers(),
            ClientMsg::PushChannels => self.push()?.watch(&self.backlog),
            ClientMsg::PushSave { channel } => {
                let kind = channel.kind;
                self.push_reply(kind, move |p| async move { p.save(channel).await })?
            }
            ClientMsg::PushKey { kind, slot, value } => self.push_reply(kind, move |p| async move { p.key(kind, slot, value).await })?,
            ClientMsg::PushTest { kind } => self.push_reply(kind, move |p| async move { p.test(kind).await })?,
            // Start from phone (phone_start.rs): its own block. The options to anyone who asks (off:
            // nothing); the two starts from the bridge's role only, through the spawn paths' own checks.
            ClientMsg::StartOptions => self.start_options(),
            // Pairing a phone and the paired devices (phone_pair.rs, Task 6): the desktop's alone
            // (the bridge's role was refused each above), only with state.db.
            ClientMsg::PhoneDevices => self.pairing()?.watch(&self.backlog),
            ClientMsg::PairStart => self.pairing()?.pair_start(&self.backlog),
            ClientMsg::PairConfirm { offer_id, name } => self.pairing()?.pair_confirm(&self.backlog, offer_id, name),
            ClientMsg::PairCancel { offer_id } => self.pairing()?.pair_cancel(&self.backlog, &offer_id),
            ClientMsg::PhoneRevoke { device_id } => self.pairing()?.revoke(&self.backlog, device_id),
            ClientMsg::PhoneUnpairAll => self.pairing()?.unpair_all(&self.backlog),
            // The Tailscale check (Task 7): read-only, run by the bridge, only when asked.
            ClientMsg::PhoneServe => self.pairing()?.serve_check(&self.backlog),
            // Web Push (phone_push.rs, Task 10): the subscription from the bridge's role only (the
            // role's rule checked its device); Send test from the desktop (refused for the role).
            ClientMsg::PhonePush(p) => {
                anyhow::ensure!(self.role == Some(kaava_ipc::Role::Bridge), "a push subscription from the phone comes through the bridge only");
                let (hub, b) = (Arc::clone(self.phone_push()?), Arc::clone(&self.backlog));
                tokio::spawn(async move { hub.op(&b, p).await });
            }
            ClientMsg::PhonePushTest { device_id } => {
                let (hub, b) = (Arc::clone(self.phone_push()?), Arc::clone(&self.backlog));
                tokio::spawn(async move { hub.test(&b, &device_id).await });
            }
            // Playbooks and their runs (the controller plan, M2.2; FEATURE_PLAYBOOKS; playbooks/):
            // nothing here types. The preview and a step's new tabs read files and start processes:
            // off this thread, a spawn under the spawn guard as every spawn is.
            ClientMsg::Playbooks => {
                self.store()?;
                self.blocking(move |m| crate::playbooks::ops::list(&m));
            }
            ClientMsg::PlaybookSave { id, text } => {
                self.store()?;
                anyhow::ensure!(text.len() <= kaava_ipc::playbooks::MAX_PLAYBOOK_BYTES, "playbook_save: {} bytes at most", kaava_ipc::playbooks::MAX_PLAYBOOK_BYTES);
                self.blocking(move |m| crate::playbooks::ops::save(&m, id, text));
            }
            ClientMsg::PlaybookDelete { id } => {
                self.store()?;
                self.blocking(move |m| crate::playbooks::ops::delete(&m, id));
            }
            ClientMsg::RunCheck { project, playbook_id, playbook, goal, picks } => {
                self.store()?;
                crate::playbooks::format::goal_ok(&goal).map_err(|e| anyhow!("run_check: {e}"))?;
                anyhow::ensure!(!project.trim().is_empty() && picks.len() <= kaava_ipc::playbooks::MAX_STEPS, "run_check: a project folder, and a pick per step at most");
                self.blocking(move |m| match crate::playbooks::ops::playbook_of(&m, playbook_id.as_deref(), playbook.as_deref()) {
                    Ok(p) => crate::playbooks::ops::check(&m, &project, &p, &goal, &picks),
                    Err(refused) => *refused,
                });
            }
            ClientMsg::RunStart { plan_id, isolate_steps } => {
                self.store()?;
                self.blocking(move |m| crate::playbooks::ops::start(&m, &plan_id, &isolate_steps));
            }
            ClientMsg::RunSpawn { run_id, step, cols, rows } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let sink = Arc::clone(&self.backlog);
                let (cols, rows) = (cols.unwrap_or(120), rows.unwrap_or(30));
                self.blocking(move |m| {
                    let reply = crate::playbooks::ops::spawn(&m, &run_id, &step, cols, rows, &sink);
                    drop(guard);
                    reply
                });
            }
            ClientMsg::RunSkip { run_id, step } => {
                let reply = match manager.runs().skip(&run_id, &step) {
                    Ok(info) => ServerMsg::Run { run: Box::new(info) },
                    Err(reason) => ServerMsg::RunRefused { reason, run_id: Some(run_id), step: Some(step), detail: None },
                };
                self.backlog.send(reply);
            }
            ClientMsg::RunRetarget { run_id, from, to, step, keep } => {
                self.backlog.send(crate::playbooks::ops::retarget(manager, &run_id, from, to, step.as_deref(), keep));
            }
            ClientMsg::RunEnd { run_id } => {
                if let Err(reason) = manager.runs().end(&run_id) {
                    self.backlog.send(ServerMsg::RunRefused { reason, run_id: Some(run_id), step: None, detail: None });
                }
            }
            ClientMsg::WatchRuns => {
                self.store()?;
                manager.runs().watch(&self.backlog);
            }
            ClientMsg::PlaybookReply { session_id, after } => {
                self.store()?;
                self.blocking(move |m| crate::playbooks::ops::reply(&m, session_id, after));
            }
            ClientMsg::TeamReply { session_id, after } => {
                self.store()?;
                self.blocking(move |m| crate::playbooks::ops::team_reply(&m, session_id, after));
            }
            ClientMsg::StartSession(req) => self.phone_start(move |m, l, now| crate::phone_start::start(m, l, req, now))?,
            ClientMsg::ResumeSession(req) => self.phone_start(move |m, l, now| crate::phone_start::resume(m, l, req, now))?,
            // Launch profiles and the key store (the adapters plan, §4; FEATURE_PROFILES): each on the
            // blocking pool (the state thread, DPAPI), its replies in order. A key's value is in
            // `SecretSet` only, and dropped (zeroed) once wrapped.
            ClientMsg::Profiles => self.profiles_reply(|store, used| Ok(vec![crate::profiles::reply(store, used)?]))?,
            ClientMsg::ProfileSave { profile } => self.profiles_reply(move |store, used| crate::profiles::save(store, profile, used))?,
            ClientMsg::ProfileDelete { id } => self.profiles_reply(move |store, used| crate::profiles::delete(store, id, used))?,
            ClientMsg::ProjectProfile { project, profile_id } => self.profiles_reply(move |store, used| crate::profiles::project(store, project, profile_id, used))?,
            ClientMsg::SecretSet { name, value } => self.profiles_reply(move |store, used| crate::profiles::secret_set(store, name, value, used))?,
            ClientMsg::SecretDelete { id } => self.profiles_reply(move |store, used| crate::profiles::secret_delete(store, id, used))?,
            // Shell profiles Kaava suggests (FEATURE_SHELL_COMMAND): Windows Terminal's settings,
            // read only, and the shells installed; file checks only, off the runtime.
            ClientMsg::ShellSuggestions => {
                let backlog = Arc::clone(&self.backlog);
                tokio::task::spawn_blocking(move || backlog.send(ServerMsg::ShellSuggestions { list: crate::shell_profiles::suggestions() }));
            }
            ClientMsg::ProfileTemplates => {
                let _ = self.backlog.send(ServerMsg::ProfileTemplates { templates: crate::profiles_templates::wire() });
            }
            ClientMsg::ProfileFolder { profile_id, template_id } => self.profiles_reply(move |store, used| crate::profiles::folder(store, profile_id, template_id, used))?,
            // A project's model and effort (FEATURE_PROJECT_MODEL), and the one Claude settings write,
            // which only a token from a preview the user was shown can make.
            ClientMsg::ProjectModels { project } => self.profiles_reply(move |store, _| Ok(vec![crate::project_model::reply(store, project.as_deref())?]))?,
            ClientMsg::ProjectModelSet { project, model, effort } => self.profiles_reply(move |store, _| crate::project_model::set(store, project, model, effort))?,
            ClientMsg::ClaudeSettingPreview { project, key, value, undo } => self.profiles_reply(move |store, _| {
                Ok(vec![match undo {
                    Some(id) => crate::project_model::undo_preview(store, project, key, value, id)?,
                    None => crate::project_model::preview(project, key, value),
                }])
            })?,
            ClientMsg::ClaudeSettingWrite { token } => self.profiles_reply(move |store, _| crate::project_model::write(store, &token))?,
            // A team's subagent files (FEATURE_AGENT_FILES): written only with a preview's token and
            // exactly the texts that preview showed.
            ClientMsg::AgentFiles { project } => self.profiles_reply(move |store, _| Ok(vec![crate::agent_files::reply(store, &project, None)?]))?,
            // A team with its lead in its own worktree: the same files there too (the E2E fixes, B3).
            ClientMsg::AgentFilesPreview { project, team, isolate, undo, effort_only, lead } => {
                let mirror = lead.filter(|_| team.is_some()).and_then(|id| lead_root(manager, std::path::Path::new(project.trim()), id));
                self.profiles_reply(move |store, _| Ok(vec![crate::agent_files::preview_with(store, project, team.map(|t| *t), isolate, undo, effort_only, mirror)?]))?
            }
            // A team's preview written is the playbook runner's `team_approved` fact (the Chief of
            // Staff's preset, §2.8): the user's Approve, never Kaava's.
            ClientMsg::AgentFilesWrite { token, files, mirror_files } => self.profiles_reply(team_approved(manager.runs(), move |store, approved| crate::agent_files::write(store, &token, &files, &mirror_files, approved)))?,
            // The Chief of Staff (its plan, §5; FEATURE_COS; cos/): every read off this thread; the
            // only writes are Kaava's own rows in state.db (never a file in the project: R3).
            ClientMsg::CosFolder { project } => {
                self.store()?;
                anyhow::ensure!(std::path::Path::new(&project).is_absolute(), "cos_folder: not an absolute folder");
                let (cos, backlog) = (Arc::clone(&self.shared.cos), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || _ = backlog.send(cos.once(&project)));
            }
            ClientMsg::SetCosFolder { project, folder, leeway, heartbeat_min } => {
                anyhow::ensure!(std::path::Path::new(&project).is_absolute(), "set_cos_folder: not an absolute folder");
                anyhow::ensure!(crate::cos::folder_ok(&folder), "set_cos_folder: the folder must be plain and under the project");
                let cos = Arc::clone(&self.shared.cos);
                self.profiles_reply(move |store, _| {
                    let key = crate::plan_watch::key_of(&project);
                    let f = folder.trim_end_matches('/').to_owned();
                    store.exec(move |db| crate::state::cos::set(db, &key, &f, leeway, heartbeat_min))?;
                    Ok(if cos.refresh(&project) { vec![] } else { vec![cos.once(&project)] })
                })?;
            }
            ClientMsg::WatchCos { project, leads } => {
                self.store()?;
                let ids: Vec<SessionId> = leads.iter().map(|l| l.session_id).collect();
                self.shared.cos.watch(&project, leads, &self.backlog)?;
                // A lead named now (E2E run 4): its conversation is remembered, and an open card
                // built before it was named is built again (as a lead's: its worktree branch).
                let manager = &self.shared.manager;
                for id in ids {
                    if let Some(conv) = manager.link_of(id).and_then(|l| l.conversation_id) {
                        self.shared.cos.lead_linked(id, &conv);
                    }
                    if !self.shared.reviews.open_for(id).is_empty() {
                        crate::review::refresh(manager, &self.shared.reviews, id);
                    }
                }
            }
            ClientMsg::UnwatchCos { project } => self.shared.cos.unwatch(&project, &self.backlog),
            ClientMsg::QuestionsReply { session_id, after } => self.blocking(move |m| crate::cos::questions::reply(&m, session_id, after)),
            ClientMsg::OfferDismiss { project, id, never } => {
                anyhow::ensure!(!id.is_empty() && id.len() <= 128, "offer_dismiss: no offer id");
                let cos = Arc::clone(&self.shared.cos);
                self.profiles_reply(move |store, _| {
                    let key = crate::plan_watch::key_of(&project);
                    store.exec(move |db| crate::state::cos::dismiss(db, &key, &id, never))?;
                    Ok(if cos.refresh(&project) { vec![] } else { vec![cos.once(&project)] })
                })?;
            }
            // Change requests and mockups (docs/plans/2026-11-29-change-requests-and-mockups.md,
            // §5; FEATURE_MOCKUPS): Kaava's own data folder only (R3), every file read and copy off
            // this thread.
            ClientMsg::InboxStage { project, from, name } => {
                anyhow::ensure!(std::path::Path::new(&project).is_absolute(), "inbox_stage: not an absolute folder");
                anyhow::ensure!(!name.is_empty() && name.chars().count() <= 260, "inbox_stage: no file name");
                let hub = self.mockups()?;
                self.blocking(move |_| hub.stage(&project, &from, &name));
            }
            ClientMsg::InboxRemove { id } => {
                let hub = self.mockups()?;
                self.blocking(move |_| hub.remove(&id).unwrap_or_else(|e| ServerMsg::Error { message: format!("{e:#}") }));
            }
            // Read where the goal is read (the lead's worktree when the watch follows one), in the
            // project's Chief of Staff folder: its mockups\ and shots\ only.
            ClientMsg::ImageRead { project, path } => {
                anyhow::ensure!(std::path::Path::new(&project).is_absolute(), "image_read: not an absolute folder");
                let hub = self.mockups()?;
                let store = Arc::clone(self.store()?);
                let root = self.shared.cos.root_of(&project);
                self.blocking(move |_| {
                    let key = crate::plan_watch::key_of(&project);
                    let folder = store.exec(move |db| crate::state::cos::settings(db, &key)).map(|s| s.folder).unwrap_or_else(|_| kaava_ipc::cos::DEFAULT_FOLDER.into());
                    let read_root = root.unwrap_or_else(|| std::path::PathBuf::from(&project));
                    hub.image_read(&project, &path, &crate::mockups::image::Roots { read_root: &read_root, folder: &folder })
                });
            }
            // Capture (§3.7): this PC's own pages only, in a hidden headless Edge; the in-page OK is
            // the user's ("Allow for this project" kept here, "Just this once" sends `capture` alone).
            ClientMsg::CaptureAllow { project, origin } => {
                anyhow::ensure!(std::path::Path::new(&project).is_absolute(), "capture_allow: not an absolute folder");
                self.mockups()?.capture_allow(&project, &origin)?;
            }
            ClientMsg::Capture { project, target, w, h, screen } => {
                anyhow::ensure!(std::path::Path::new(&project).is_absolute(), "capture: not an absolute folder");
                let hub = self.mockups()?;
                let worktree = self.shared.cos.root_of(&project);
                self.blocking(move |_| hub.capture(&project, &target, w, h, screen.as_deref(), worktree.as_deref()));
            }
            ClientMsg::CaptureHand { id } => {
                let hub = self.mockups()?;
                self.blocking(move |_| hub.capture_hand(&id).unwrap_or_else(|e| ServerMsg::Error { message: format!("capture_hand: {e:#}") }));
            }
            // Smart mode's drill-down (Part S): a tab's Agent calls, read once, on this request.
            ClientMsg::SpawnFacts { session_id } => self.blocking(move |m| m.spawn_facts(session_id)),
            ClientMsg::List => {
                let sessions = if self.state_client { manager.list_with_restored() } else { manager.list() };
                self.backlog.send(ServerMsg::Sessions { sessions });
            }
            ClientMsg::Attach { session_id } => {
                if self.attached.contains_key(&session_id) {
                    // While the session lives, its attachment is still streaming (or about to be
                    // resynced). Once it has exited, a re-attach replaces the attachment, whether
                    // or not that has finished delivering the exit.
                    if manager.is_alive(session_id) {
                        bail!("already attached to session {session_id}");
                    }
                    self.detach(session_id);
                }
                self.attach(session_id)?;
            }
            ClientMsg::Detach { session_id } => self.detach(session_id),
            ClientMsg::Input { session_id, data } => {
                self.backlog.note_input(session_id);
                manager.send_input(session_id, data.into_bytes())?;
            }
            ClientMsg::Resize { session_id, cols, rows } => {
                // A phone holds the size: this one is kept, and the client told what it is now.
                if let Some(held) = manager.resize(session_id, cols, rows)? {
                    self.backlog.send(held);
                }
            }
            ClientMsg::Kill { session_id } => manager.kill(session_id)?,
            ClientMsg::Shutdown => self.shared.shutdown.notify_one(),
            ClientMsg::Focus { session_id } => {
                self.backlog.set_focus(Some(session_id));
                // A spinner turn held back while it was not shown is due now (signals.rs).
                if self.watching {
                    manager.signals_shown(session_id);
                }
            }
            ClientMsg::Pause { session_id } => self.pause(session_id)?,
            ClientMsg::Resume { session_id } => self.resume(session_id)?,
            // Once per connection: a second one would double every message.
            ClientMsg::WatchSignals if !self.watching => {
                self.watching = true;
                manager.watch_signals(&self.backlog);
            }
            ClientMsg::WatchSignals => {}
            // Once per connection, as `watch_signals`.
            ClientMsg::WatchLinks if !self.watching_links => {
                self.watching_links = true;
                manager.watch_links(&self.backlog);
            }
            ClientMsg::WatchLinks => {}
            // The hook feed (M8): once per connection; the rest answer this connection only.
            ClientMsg::WatchHooks if !self.watching_hooks => {
                self.watching_hooks = true;
                manager.hooks().watch(&self.backlog);
            }
            ClientMsg::WatchHooks => {}
            // Missions: once per connection; the rest change the book and go to every watcher.
            ClientMsg::WatchMissions if !self.watching_missions => {
                self.watching_missions = true;
                manager.hooks().missions().watch(&self.backlog);
            }
            ClientMsg::WatchMissions => {}
            ClientMsg::WatchCards => {
                if !std::mem::replace(&mut self.watching_cards, true) {
                    manager.watch_cards(&self.backlog);
                }
            }
            ClientMsg::RenameMission { id, title } => manager.hooks().missions().rename(id, &title),
            ClientMsg::MergeMissions { from, into } => manager.hooks().missions().merge(from, into),
            ClientMsg::SplitMission { session_id } => manager.hooks().missions().split(session_id, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)),
            ClientMsg::AgentReport { session_id, agent } => {
                self.backlog.send(ServerMsg::AgentReport(manager.hooks().report(session_id, agent.as_deref())));
            }
            ClientMsg::AskDetail { session_id, ask } => {
                self.backlog.send(manager.hooks().ask_detail(session_id, ask));
            }
            ClientMsg::HooksStatus => {
                self.backlog.send(ServerMsg::HooksStatus(manager.hooks().status()));
            }
            ClientMsg::HooksTest => {
                let (hooks, backlog) = (Arc::clone(manager.hooks()), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let exe = crate::hook_hub::forwarder_exe();
                    let reply = tokio::task::spawn_blocking(move || hooks.test(&exe)).await.unwrap_or_default();
                    backlog.send(ServerMsg::HooksTest(reply));
                });
            }
            // The Spy (the Spy plan, Task 4): once per connection, as `watch_signals`.
            ClientMsg::WatchSpy if !self.watching_spy => {
                self.watching_spy = true;
                manager.watch_spy(&self.backlog, false);
            }
            // As `watch_spy`, the states of one pass in one `spies` (SM1).
            ClientMsg::WatchSpyBatched if !self.watching_spy => {
                self.watching_spy = true;
                manager.watch_spy(&self.backlog, true);
            }
            ClientMsg::WatchSpy | ClientMsg::WatchSpyBatched => {}
            // What this client reads (the change-request plan, CM-A1): the plans it watches are
            // sent again as it reads them.
            // ---- ACP agents (the ACP plan, §4; FEATURE_ACP) ----
            ClientMsg::AcpSessions => {
                let hub = self.acp();
                hub.listen(&self.backlog);
                let backlog = Arc::clone(&self.backlog);
                tokio::task::spawn_blocking(move || backlog.send(ServerMsg::AcpSessions { list: hub.list(), ended: hub.ended() }));
            }
            ClientMsg::AcpStart { agent, cwd, profile, command, label } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, hub) = (Arc::clone(manager), Arc::clone(&self.backlog), self.acp());
                tokio::task::spawn_blocking(move || {
                    let reply = match acp_launch(&manager, &agent, &cwd, profile.as_deref(), command.as_deref(), label) {
                        Ok(start) => match hub.start(start) {
                            Ok(info) => ServerMsg::AcpSession { info },
                            Err((reason, detail)) => ServerMsg::AcpRefused { agent, reason, detail: Some(detail) },
                        },
                        Err((reason, detail)) => ServerMsg::AcpRefused { agent, reason, detail },
                    };
                    drop(guard);
                    backlog.send(reply);
                });
            }
            ClientMsg::AcpResume { row } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, hub) = (Arc::clone(manager), Arc::clone(&self.backlog), self.acp());
                tokio::task::spawn_blocking(move || {
                    let reply = match acp_resume(&manager, &hub, row) {
                        Ok(info) => ServerMsg::AcpSession { info },
                        Err((agent, reason, detail)) => ServerMsg::AcpRefused { agent, reason, detail },
                    };
                    drop(guard);
                    backlog.send(reply);
                });
            }
            ClientMsg::AcpWatch { id, from_seq } => {
                if !self.acp().watch(&self.backlog, id, from_seq) {
                    self.backlog.send(ServerMsg::AcpActRefused { id, op: "acp_watch".into(), reason: kaava_ipc::acp::AcpActRefusal::UnknownSession });
                }
            }
            ClientMsg::AcpUnwatch { id } => self.acp().unwatch(&self.backlog, id),
            ClientMsg::AcpPrompt { id, prompt_id, text } => {
                let reply = self.acp_reply();
                self.acp().prompt(id, prompt_id, text, reply);
            }
            ClientMsg::AcpCancel { id } => match self.acp().session(id) {
                Some(s) => s.cancel(),
                None => self.acp_refused(id, "acp_cancel", kaava_ipc::acp::AcpActRefusal::UnknownSession),
            },
            ClientMsg::AcpClose { id } => {
                if !self.acp().close(id) {
                    self.acp_refused(id, "acp_close", kaava_ipc::acp::AcpActRefusal::UnknownSession);
                }
            }
            ClientMsg::AcpSetMode { id, mode_id, confirmed } => {
                let r = match self.acp().session(id) {
                    Some(s) => s.set_mode(mode_id, confirmed, self.acp_reply()),
                    None => Err(kaava_ipc::acp::AcpActRefusal::UnknownSession),
                };
                if let Err(reason) = r {
                    self.acp_refused(id, "acp_set_mode", reason);
                }
            }
            ClientMsg::AcpAuthenticate { id, method_id } => {
                let r = match self.acp().session(id) {
                    Some(s) => s.authenticate(method_id, self.acp_reply()),
                    None => Err(kaava_ipc::acp::AcpActRefusal::UnknownSession),
                };
                if let Err(reason) = r {
                    self.acp_refused(id, "acp_authenticate", reason);
                }
            }
            // The user's click: the only `selected` answer (answer.rs). The bridge's role never gets
            // here (its rule refuses every ACP message until Task X8), and is refused if it did.
            ClientMsg::AcpAnswer { id, request_id, option_id } => {
                let who = if self.role == Some(kaava_ipc::Role::Bridge) { crate::agents::acp::answer::Who::Phone } else { crate::agents::acp::answer::Who::Desktop };
                let reply = match self.acp().answer(id, &request_id, &option_id, who) {
                    Ok(()) => ServerMsg::AcpAnswered { id, request_id },
                    Err(reason) => ServerMsg::AcpAnswerRefused { id, request_id, reason },
                };
                self.backlog.send(reply);
            }
            ClientMsg::AcpList { agent, cwd } => {
                let (hub, backlog) = (self.acp(), Arc::clone(&self.backlog));
                let to = Arc::downgrade(&self.backlog);
                let (a, c) = (agent.clone(), cwd.clone());
                let reply: crate::agents::acp::session::ListReply = Box::new(move |r| {
                    if let Some(b) = to.upgrade() {
                        crate::agents::acp::hub::Hub::conversations(&b, a, c, r);
                    }
                });
                match hub.live_of(&agent, &cwd) {
                    Some(s) => s.list(reply),
                    None => {
                        let manager = Arc::clone(manager);
                        tokio::task::spawn_blocking(move || {
                            let refused = match acp_launch(&manager, &agent, &cwd, None, None, None) {
                                Ok(start) if agent != kaava_ipc::acp::ACP_CUSTOM => (!hub.probe_list(start.label, cwd.clone(), &start.spec, reply)).then_some(kaava_ipc::acp::AcpActRefusal::Failed),
                                _ => Some(kaava_ipc::acp::AcpActRefusal::NotOffered),
                            };
                            if let Some(e) = refused {
                                crate::agents::acp::hub::Hub::conversations(&backlog, agent, cwd, Err(e));
                            }
                        });
                    }
                }
            }
            ClientMsg::ClientFeatures { features } => {
                self.reads_acp = features.iter().any(|f| f == kaava_ipc::FEATURE_ACP);
                let on = features.iter().any(|f| f == kaava_ipc::FEATURE_COS_CHANGES);
                if on != self.backlog.reads_plan_changes() {
                    self.backlog.set_plan_changes(on);
                    self.shared.plans.resend(&self.backlog);
                }
            }
            ClientMsg::SpyDetail { session_id, child } => {
                self.backlog.send(manager.spy_detail(session_id, &child));
            }
            // The collision radar (its plan, Task 5): once per connection, as `watch_spy`.
            ClientMsg::WatchCollisions if !self.watching_collisions => {
                self.watching_collisions = true;
                manager.radar().listen(&self.backlog);
            }
            ClientMsg::WatchCollisions => {}
            ClientMsg::CollisionDismiss { id } => manager.radar().dismiss(&id),
            ClientMsg::TouchedFiles { session_id } => {
                self.backlog.send(ServerMsg::TouchedFiles { session_id, files: manager.radar().touched_files(session_id) });
            }
            ClientMsg::ResumeCheck { session_id } => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let reply = tokio::task::spawn_blocking(move || manager.resume_check(session_id)).await;
                    backlog.send(reply.unwrap_or_else(|e| ServerMsg::Error { message: format!("resume check failed: {e}") }));
                });
            }
            ClientMsg::Brief { session_id } => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let reply = tokio::task::spawn_blocking(move || manager.brief(session_id)).await;
                    backlog.send(match reply {
                        Ok(Ok(brief)) => ServerMsg::Brief { session_id, brief: Box::new(brief) },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("brief: {e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("brief failed: {e}") },
                    });
                });
            }
            ClientMsg::ResumeAgent { session_id, mode, folder, profile, conversation } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, to) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.reply());
                tokio::spawn(async move {
                    // The checks run again here, under the spawn's own guard (a writer may have
                    // started since the check).
                    let reply = tokio::task::spawn_blocking(move || manager.resume_agent(session_id, mode, folder, profile, conversation)).await;
                    drop(guard);
                    // In a `request`: with its id, a failed start too (found 2026-12-29: no client could
                    // tell whose it was).
                    to.send(&backlog, match reply {
                        Ok(Ok(m)) => m,
                        Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("resume failed: {e}") },
                    });
                });
            }
            // Kaava's conversation picker (the resume-ux lane): a folder's conversations, read off
            // the runtime (each transcript's two ends only); and a Resume of one in a new tab.
            ClientMsg::Conversations { cwd } => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let at = cwd.clone();
                    let reply = tokio::task::spawn_blocking(move || manager.conversations(&at)).await;
                    backlog.send(match reply {
                        Ok(conversations) => ServerMsg::Conversations { cwd, conversations },
                        Err(e) => ServerMsg::Error { message: format!("conversations failed: {e}") },
                    });
                });
            }
            ClientMsg::ResumeIn { cwd, conversation, mode, cols, rows, agent } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, turn) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.turn());
                tokio::spawn(async move {
                    // The checks run here, under the spawn's own guard, as a tab's Resume.
                    let reply = tokio::task::spawn_blocking(move || manager.resume_in(cwd, conversation, mode, cols, rows, agent.as_deref())).await;
                    drop(guard);
                    let reply = match reply {
                        Ok(Ok(m)) => m,
                        Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("resume failed: {e}") },
                    };
                    turn.send(&backlog, [reply]).await;
                });
            }
            ClientMsg::LoadState { client } => {
                records::check_client(&client)?;
                let store = Arc::clone(manager.store().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))?);
                self.state_client = true;
                self.client = Some(client.clone());
                if self.role.is_none() && client.starts_with("native") {
                    store.saving().watch(&self.backlog);
                }
                // A desktop (not the bridge): told of each start from the phone, to make its tab.
                if self.role.is_none() {
                    self.shared.starts.desktop(&self.backlog);
                    // And a toast's click opens its tab there; its process holds back toasts while in front.
                    if let (Some(t), Some((peer, local)), "desktop") = (&self.shared.toasts, self.ends, client.as_str()) {
                        t.desktop(&self.backlog, peer, local);
                    }
                }
                let backlog = Arc::clone(&self.backlog);
                tokio::spawn(async move {
                    let reply = match store.exec_async(move |db| records::load_state(db, &client)).await {
                        Ok(st) => ServerMsg::State {
                            restore_mode: st.restore_mode,
                            retention_days: st.retention_days,
                            window: st.window,
                            tabs: st.tabs,
                            layout: st.layout,
                            settings: st.settings,
                        },
                        Err(e) => ServerMsg::Error { message: format!("load_state failed: {e:#}") },
                    };
                    backlog.send(reply);
                });
            }
            ClientMsg::SaveWindow { client, placement } => {
                records::check_client(&client)?;
                records::check_placement(&placement)?;
                self.store()?.submit(move |db| log_failure("the window placement", records::save_window(db, &client, &placement)));
            }
            ClientMsg::SaveLayout { client, tabs, layout } => {
                records::check_client(&client)?;
                records::check_layout(&tabs, &layout)?;
                if self.role.is_none() && client.starts_with("native") {
                    self.store()?.saving().watch(&self.backlog);
                }
                self.store()?.save("the layout", move |db| records::save_layout(db, &client, &tabs, &layout));
                // Project binders: the tabs moved this run keep their binder in their new rows.
                if let Some(b) = &self.shared.binders {
                    b.tabs_saved();
                }
            }
            ClientMsg::SetSetting { key, value } => {
                records::check_setting(&key, &value)?;
                // The phone companion's switch: the bridge starts or stops at once.
                if key == "phone" {
                    self.shared.bridge.set_on(value == "on");
                    if let Some(p) = &self.shared.phone_push {
                        p.set_phone(value == "on");
                    }
                }
                // Windows notifications' switch: listened for at once, or no more.
                if key == kaava_ipc::OS_NOTIFY_SETTING
                    && let Some(t) = &self.shared.toasts
                {
                    t.set_on(value == "on");
                }
                // Screens are saved only under the restore mode that restores them.
                if key == "restore_mode" {
                    let mode = serde_json::from_value(serde_json::Value::String(value.clone()))?;
                    manager.set_restore_mode(mode);
                }
                // The hook feed's switch (M8): its intake starts or stops at once.
                if key == kaava_ipc::hooks::HOOKS_SETTING {
                    manager.hooks().set_on(value == "on");
                }
                // Kaava Remote's switch: taken or refused from the next message on.
                if key == kaava_ipc::PHONE_REMOTE_SETTING {
                    manager.set_phone_remote(value == "on");
                    if value != "on" {
                        self.shared.desk.off();
                    }
                }
                if key == kaava_ipc::missions::TITLES_SETTING {
                    manager.hooks().missions().set_titles(value == "on");
                }
                let phone_start = key == kaava_ipc::PHONE_START_SETTING;
                self.store()?.submit(move |db| log_failure("a setting", records::set_setting(db, &key, &value)));
                // "Allow starting sessions from my phone" changed: each phone that asked is told at
                // once (after the write: the state thread works in order).
                if phone_start {
                    self.start_options_to_watchers();
                }
            }
            ClientMsg::SetSaveScreen { session_id, on } => {
                self.store()?;
                manager.set_save_screen(session_id, on)?;
            }
            ClientMsg::SetProjectSaveScreens { path, on } => {
                if path.is_empty() || path.len() > 4096 {
                    bail!("bad project folder");
                }
                self.store()?.submit(move |db| log_failure("a project's default", records::set_project_save_screens(db, &path, on)));
            }
            ClientMsg::ClearSaved { session_id } => {
                self.store()?;
                if session_id.is_none() {
                    self.shared.desk.log.lock().unwrap().clear();
                }
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let reply = match tokio::task::spawn_blocking(move || manager.clear_saved(session_id)).await {
                        Ok(Ok(())) => ServerMsg::Cleared { session_id },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("clear failed: {e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("clear failed: {e}") },
                    };
                    backlog.send(reply);
                });
            }
            ClientMsg::Reopen { session_id } => {
                self.store()?;
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog, turn) = (Arc::clone(manager), Arc::clone(&self.backlog), self.in_order.turn());
                tokio::spawn(async move {
                    let reopened = tokio::task::spawn_blocking(move || {
                        // Its own folder, or the profile folder if that is gone.
                        let cwd = manager.restored_cwd(session_id).filter(|c| std::path::Path::new(c).is_dir());
                        // Its profile again, by id (the adapters plan, §2.4); refused if it is gone.
                        let profile = manager.tab_profile(session_id).map_err(|name| anyhow!("its profile {name} is gone: start a new tab instead"))?;
                        let (spec, keys) = programs::spawn_spec_profiled(kaava_ipc::Program::Shell, cwd, 80, 24, profile.as_ref(), &manager.secrets()).map_err(|e| anyhow!(e))?;
                        manager.reopen_with(session_id, spec, crate::profiles::Launch::new(profile.as_ref(), keys))
                    })
                    .await;
                    drop(guard);
                    let reply = match reopened {
                        Ok(Ok(session)) => ServerMsg::Spawned { session },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("reopen failed: {e}") },
                    };
                    turn.send(&backlog, [reply]).await;
                });
            }
            // Repo watching (FEATURE_REPO; repo/watch.rs): answered from the cache, never a git run
            // on this thread.
            ClientMsg::WatchRepo { path } => self.shared.repos.watch(&self.backlog, &path).map_err(|e| anyhow!("watch_repo: {e}"))?,
            ClientMsg::UnwatchRepo { path } => self.shared.repos.unwatch(&self.backlog, &path),
            // The review (FEATURE_REVIEW; review/): Approve writes one row and runs no git.
            ClientMsg::ReviewApprove { session_id, seen_to } => {
                self.store()?;
                let (manager, backlog, hub) = (Arc::clone(manager), Arc::clone(&self.backlog), Arc::clone(&self.shared.reviews));
                let runs = Arc::clone(manager.runs());
                tokio::spawn(async move {
                    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
                    let hub2 = Arc::clone(&hub);
                    let reply = tokio::task::spawn_blocking(move || crate::review::approve(&manager, &hub2, session_id, at, seen_to)).await;
                    match reply {
                        // The reply first, then the mark to every watcher (this one too); a refusal (`seen_to`) has none.
                        Ok(Ok((m, mark))) => {
                            backlog.send(m);
                            if let Some(mark) = mark {
                                hub.publish(session_id, mark);
                                // A run's `approved:` steps (the controller plan, MC12).
                                runs.approved(session_id, at);
                            }
                        }
                        Ok(Err(e)) => _ = backlog.send(ServerMsg::Error { message: format!("review_approve: {e:#}") }),
                        Err(e) => _ = backlog.send(ServerMsg::Error { message: format!("review_approve failed: {e}") }),
                    }
                });
            }
            // The card opened: its review now, then again on each change while open (review/).
            ClientMsg::ReviewOpen { session_id } => {
                self.shared.reviews.open(&self.backlog, session_id);
                let (manager, backlog, hub) = (Arc::clone(manager), Arc::clone(&self.backlog), Arc::clone(&self.shared.reviews));
                tokio::spawn(async move {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
                    let reply = tokio::task::spawn_blocking(move || crate::review::review(&manager, &hub, manager.radar().as_ref(), session_id, now)).await;
                    backlog.send(match reply {
                        Ok(Ok(review)) => ServerMsg::Review { session_id, review: Box::new(review) },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("review_open: {e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("review_open failed: {e}") },
                    });
                });
            }
            ClientMsg::ReviewClose { session_id } => self.shared.reviews.close(&self.backlog, session_id),
            ClientMsg::WatchReviews if !self.watching_reviews => {
                self.store()?;
                self.watching_reviews = true;
                let (manager, backlog, hub) = (Arc::clone(manager), Arc::clone(&self.backlog), Arc::clone(&self.shared.reviews));
                tokio::spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        let marks = crate::review::marks_all(&manager, &hub);
                        hub.listen(&backlog, marks);
                    })
                    .await;
                });
            }
            ClientMsg::WatchReviews => {}
            ClientMsg::RepoView { shown, minimized } => self.shared.repos.view(&self.backlog, shown.as_deref(), minimized),
            // Peek (FEATURE_PEEK; peek.rs): the first frame now, then on output, paced.
            ClientMsg::PeekStart { session_id, fps } => manager.peek_start(self.peek_sink(), session_id, fps)?,
            ClientMsg::PeekStop { session_id } => manager.peek_stop(self.peek_key(), session_id),
            // The composer (the controller plan, M1.1; compose.rs): checked and typed under each
            // recipient's lock, receipts to this connection.
            ClientMsg::Compose { id, to, text, hold } => manager.compose(&id, &to, &text, hold, &self.backlog)?,
            ClientMsg::CancelHeld { id, session_id } => manager.cancel_held(&id, session_id),
            ClientMsg::SendHeld { id, session_id } => manager.send_held(&id, session_id),
            // The timeline (FEATURE_TIMELINE; timeline/): read from `state.db`, off this thread.
            ClientMsg::TimelineOpen { session_id } => {
                self.store()?;
                // Shown first, then listed: an event stored meanwhile comes twice, never not at all.
                self.shared.timeline.open(&self.backlog, session_id);
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let reply = tokio::task::spawn_blocking(move || crate::timeline::listing(&manager, session_id)).await;
                    backlog.send(match reply {
                        Ok(Ok(m)) => m,
                        Ok(Err(e)) => ServerMsg::Error { message: format!("timeline_open: {e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("timeline_open failed: {e}") },
                    });
                });
            }
            ClientMsg::TimelineAt { session_id, frame, git } => {
                self.store()?;
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let reply = tokio::task::spawn_blocking(move || crate::timeline::at(&manager, session_id, frame, git)).await;
                    backlog.send(match reply {
                        Ok(Ok(m)) => m,
                        Ok(Err(e)) => ServerMsg::Error { message: format!("timeline_at: {e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("timeline_at failed: {e}") },
                    });
                });
            }
            ClientMsg::TimelineClose { session_id } => self.shared.timeline.close(&self.backlog, session_id),
            // The quota forecaster (its plan, Task 5; usage/service.rs): a model run as of now, then
            // each change; a setting checked; the status-line line, read-only.
            ClientMsg::WatchUsage => {
                let Some(u) = manager.usage() else { bail!("usage is not available") };
                u.watch(&self.backlog, self.watching_usage);
                self.watching_usage = true;
            }
            ClientMsg::SetUsageSetting { key, value } => {
                let Some(u) = manager.usage() else { bail!("usage is not available") };
                u.set(&key, &value).map_err(|e| anyhow!(e))?;
            }
            ClientMsg::StatuslineSnippet => {
                let backlog = Arc::clone(&self.backlog);
                tokio::spawn(async move {
                    let reply = match tokio::task::spawn_blocking(crate::usage::service::snippet_now).await {
                        Ok(m) => m,
                        Err(e) => ServerMsg::Error { message: format!("statusline_snippet failed: {e}") },
                    };
                    backlog.send(reply);
                });
            }
            // The Build Map's plan (FEATURE_PLAN; plan_watch.rs): read on the hub's thread, never
            // this one; a version is opened on the state thread.
            ClientMsg::WatchPlan { path } => self.shared.plans.watch(&path, &self.backlog)?,
            ClientMsg::UnwatchPlan { path } => self.shared.plans.unwatch(&path, &self.backlog),
            // Agent teams (FEATURE_AGENT_TEAMS; agents/claude/teams.rs): read on the hub's thread.
            ClientMsg::WatchAgentTeams => self.shared.teams.watch(&self.backlog),
            ClientMsg::UnwatchAgentTeams => self.shared.teams.unwatch(&self.backlog),
            ClientMsg::PlanVersion { path, at, rev } => {
                let (plans, backlog) = (Arc::clone(&self.shared.plans), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || _ = backlog.send(plans.version(&path, at, rev)));
            }
            // The Build Map's timeline, a task's files and its source (the controller plan,
            // M2.6-M2.8): git and the store read off this thread; nothing written but the setting.
            ClientMsg::PlanHistory { path } => {
                let (plans, backlog) = (Arc::clone(&self.shared.plans), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || _ = backlog.send(plans.history(&path)));
            }
            ClientMsg::PlanTaskFiles { path, task } => {
                let (plans, backlog) = (Arc::clone(&self.shared.plans), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || _ = backlog.send(plans.task_files(&path, &task)));
            }
            ClientMsg::SetPlanSource { path, source } => self.shared.plans.set_source(&path, source)?,
            // A project folder's planning files (planning presets for an existing project):
            // metadata and capped reads, and git's `rev-parse HEAD`, off this thread; nothing written.
            ClientMsg::PlanSurvey { path } => {
                anyhow::ensure!(std::path::Path::new(&path).is_absolute(), "plan_survey: not an absolute folder");
                let backlog = Arc::clone(&self.backlog);
                tokio::task::spawn_blocking(move || _ = backlog.send(crate::plan_survey::reply(&path)));
            }
            // Run plan… (the walkthrough): a folder's plan files and shape, names, metadata and
            // capped heads, off this thread; no git, nothing written.
            ClientMsg::PlanFind { path } => {
                anyhow::ensure!(std::path::Path::new(&path).is_absolute(), "plan_find: not an absolute folder");
                let backlog = Arc::clone(&self.backlog);
                tokio::task::spawn_blocking(move || _ = backlog.send(crate::plan_find::reply(&path)));
            }
            // The radar's actions (its plan, Task 6): Esc under the send primitive's lock; Hold.
            ClientMsg::Interrupt { session_id } => {
                let reply = match manager.interrupt(session_id) {
                    crate::compose::Verdict::Type => ServerMsg::Interrupted { session_id },
                    crate::compose::Verdict::Skip(reason) | crate::compose::Verdict::Hold(reason) => ServerMsg::InterruptRefused { session_id, reason },
                };
                self.backlog.send(reply);
            }
            ClientMsg::SetHold { session_id, on } => manager.set_hold(session_id, on)?,
            ClientMsg::ViewOpen { session_id, lines } => {
                let done = if manager.phone_remote() { manager.view_open(self.view_sink(), session_id, lines) } else { Err(kaava_ipc::RemoteRefusal::Off) };
                if let Err(reason) = done {
                    self.backlog.send(ServerMsg::ViewRefused { session_id, reason });
                }
            }
            ClientMsg::ViewAck { session_id, seq } => manager.view_ack(self.peek_key(), session_id, seq),
            ClientMsg::SizeTake { session_id, cols, rows } => {
                let done = if manager.phone_remote() { manager.size_take(self.peek_key(), session_id, cols, rows) } else { Err(kaava_ipc::RemoteRefusal::Off) };
                self.backlog.send(match done {
                    Ok((cols, rows)) => ServerMsg::Sized { session_id, cols, rows, phone: true },
                    Err(reason) => ServerMsg::SizeRefused { session_id, reason },
                });
            }
            ClientMsg::RemoteDevice { device } => {
                anyhow::ensure!(self.role == Some(kaava_ipc::Role::Bridge), "a phone comes through the bridge only");
                let pin = self.shared.desk.pin.lock().unwrap();
                self.let_in = pin.lets_in(&device.id, std::time::Instant::now());
                let answer = if self.let_in { ServerMsg::RemoteUnlocked { pin: pin.is_set() } } else { ServerMsg::RemoteLocked { tries: pin.tries(&device.id) } };
                drop(pin);
                if manager.phone_remote() {
                    self.backlog.send(answer);
                    self.shared.desk.phone(self.peek_key(), Some(&device.name));
                }
                self.device = Some(device);
            }
            ClientMsg::RemoteUnlock { pin } => {
                let Some(device) = &self.device else { bail!("no phone here") };
                // The hash is slow on purpose: off the other connections' way, on this one's.
                let let_in = tokio::task::block_in_place(|| {
                    let right = self.shared.desk.unlock(&device.id, &pin, std::time::Instant::now());
                    self.save_tries();
                    right
                });
                self.let_in = let_in;
                let p = self.shared.desk.pin.lock().unwrap();
                self.backlog.send(if self.let_in { ServerMsg::RemoteUnlocked { pin: p.is_set() } } else { ServerMsg::RemoteLocked { tries: p.tries(&device.id) } });
            }
            ClientMsg::RemotePin { pin, old } => {
                anyhow::ensure!(self.role.is_none() || manager.phone_remote(), "Kaava Remote is off");
                let set = pin.is_some();
                match tokio::task::block_in_place(|| self.change_pin(pin.as_deref(), old.as_deref())) {
                    Ok(()) => {
                        self.backlog.send(ServerMsg::RemoteUnlocked { pin: set });
                        self.shared.desk.pin_changed();
                    }
                    Err(reason) => {
                        let tries = self.shared.desk.pin.lock().unwrap().tries(self.device.as_ref().map_or("", |d| &d.id));
                        self.backlog.send(ServerMsg::RemotePinRefused { reason, tries });
                    }
                }
            }
            ClientMsg::RemoteLog { clear } => {
                if clear {
                    self.shared.desk.log.lock().unwrap().clear();
                    self.store()?.submit(|db| log_failure("the phones' record", crate::phone_log::clear(db)));
                }
                self.backlog.send(ServerMsg::RemoteLog { entries: self.shared.desk.log.lock().unwrap().list() });
            }
            ClientMsg::Workspace(w) => self.shared.desk.tell(w, &self.backlog),
            ClientMsg::WatchWorkspace => {
                if manager.phone_remote() {
                    self.shared.desk.watch(&self.backlog);
                    manager.tab_states().watch(&self.backlog);
                } else {
                    self.backlog.send(ServerMsg::RemoteOff);
                }
            }
            ClientMsg::LastAnswer { session_id } => {
                // The desktop's own (its "Send answer to…"); a phone's only while Remote is on.
                let on = self.role.is_none() || manager.phone_remote();
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || {
                    let answer = if on { manager.last_answer(session_id).map(Box::new) } else { None };
                    backlog.send(ServerMsg::LastAnswer { session_id, answer });
                });
            }
            ClientMsg::Talk { session_id, conv, from, most } => {
                // As `last_answer`: the desktop's always, a phone's only while Remote is on.
                let on = self.role.is_none() || manager.phone_remote();
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || {
                    let talk = if on { manager.talk(session_id, conv.as_deref(), from, most).map(Box::new) } else { None };
                    backlog.send(ServerMsg::Talk { session_id, talk });
                });
            }
            ClientMsg::TalkStep { session_id, conv, step } => {
                // As `last_answer`: the desktop's always, a phone's only while Remote is on.
                let on = self.role.is_none() || manager.phone_remote();
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || {
                    let detail = if on { manager.talk_step(session_id, &conv, &step).map(Box::new) } else { None };
                    backlog.send(ServerMsg::TalkStep { session_id, conv, step, detail });
                });
            }
            ClientMsg::SentTalk { session_id, run, from } => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || {
                    let talk = manager.sent_talk(session_id, &run, from).map(Box::new);
                    backlog.send(ServerMsg::SentTalk { session_id, run, talk });
                });
            }
            ClientMsg::ShellCommands { session_id, run, after, most } => {
                let on = manager.phone_remote();
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || {
                    let shell = if on { manager.shell_commands(session_id, run.as_deref(), after, most).map(Box::new) } else { None };
                    backlog.send(ServerMsg::ShellCommands { session_id, shell });
                });
            }
            ClientMsg::RemoteStart { id, project, kind, cols, rows } => self.remote_start(id, project, kind, cols, rows)?,
            ClientMsg::TaskSee { task } => self.task_see(task),
            ClientMsg::TaskGive { id, session_id, agent, text } => self.task_give(id, session_id, &agent, &text),
            ClientMsg::TaskTaken { ask, task } => {
                if let Some(g) = self.shared.desk.taken(ask, task) {
                    let from = self.shared.desk.tab_name(g.lead).map(|n| format!(" from {n}")).unwrap_or_default();
                    if let Some(d) = g.device {
                        keep(&self.shared, self.shared.desk.did_as(kaava_ipc::RemoteAct::Started, &d.name, g.lead, format!("a task{from}"), crate::agents::claude::clock::now_ms()));
                    }
                }
            }
            ClientMsg::DuoStart { id, session_id, with, kind, text } => {
                let answer = if manager.phone_remote() {
                    self.shared.desk.duo_start(&self.backlog, self.device.clone(), &id, crate::duo::Wish { tab: session_id, with, kind, text: &text }, std::time::Instant::now())
                } else {
                    Some(ServerMsg::DuoStarted { id, refused: Some(kaava_ipc::RemoteRefusal::Off), why: None })
                };
                if let Some(m) = answer {
                    self.backlog.send(m);
                }
            }
            ClientMsg::DuoTaken { ask, why } => {
                if let Some(b) = self.shared.desk.duo_taken(ask, why.as_deref())
                    && let Some(d) = b.device
                {
                    keep(&self.shared, self.shared.desk.did_as(kaava_ipc::RemoteAct::Started, &d.name, b.tab, b.what, crate::agents::claude::clock::now_ms()));
                }
            }
            ClientMsg::DuoStop { run } => {
                if manager.phone_remote() {
                    self.shared.desk.tell_desktops(&ServerMsg::DuoStopAsked { run });
                } else {
                    self.backlog.send(ServerMsg::RemoteOff);
                }
            }
            ClientMsg::RemoteClose { session_id } => {
                if manager.phone_remote() {
                    if manager.is_alive(session_id) || self.shared.desk.tab_name(session_id).is_some() {
                        self.recorded(kaava_ipc::RemoteAct::Closed, session_id, None);
                    }
                    let (shared, backlog) = (Arc::clone(&self.shared), Arc::clone(&self.backlog));
                    tokio::task::spawn_blocking(move || {
                        shared.manager.close(session_id, std::time::Duration::from_secs(5));
                        let m = ServerMsg::RemoteClosed { session_id };
                        shared.desk.tell_desktops(&m);
                        backlog.send(m);
                    });
                }
            }
            ClientMsg::SizeRelease { session_id } => manager.size_release(session_id),
            ClientMsg::PcUse => {
                if manager.phone_remote() {
                    self.backlog.send(ServerMsg::PcUse { idle_ms: crate::remote::pc_idle().as_millis() as u64 });
                }
            }
            ClientMsg::ViewScroll { session_id, lines } => {
                if manager.phone_remote() {
                    manager.view_scroll(session_id, lines);
                }
            }
            ClientMsg::ViewClose { session_id } => manager.view_close(self.peek_key(), Some(session_id)),
            ClientMsg::PhotoPut { id, data } => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::task::spawn_blocking(move || {
                    let kept = if manager.phone_remote() { data_dir(&manager).map_err(|_| kaava_ipc::RemoteRefusal::Failed).and_then(|d| crate::photos::put(&d, &data)) } else { Err(kaava_ipc::RemoteRefusal::Off) };
                    let (photo, refused) = kept.map_or_else(|no| (None, Some(no)), |p| (Some(p), None));
                    backlog.send(ServerMsg::PhotoKept { id, photo, refused });
                });
            }
            // With pictures: each takes the agent a moment, and nothing else waits for that.
            ClientMsg::RemoteInput(r) if !r.photos.is_empty() && manager.phone_remote() => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                self.recorded(kaava_ipc::RemoteAct::Typed, r.session_id, None);
                tokio::spawn(async move {
                    let done = match data_dir(&manager) {
                        Ok(d) => crate::photos::give(&manager, &d, &r).await,
                        Err(_) => Err(kaava_ipc::RemoteRefusal::Failed),
                    };
                    backlog.send(match done {
                        Ok(()) => ServerMsg::RemoteInputOk { id: r.id },
                        Err(reason) => ServerMsg::RemoteInputRefused { id: r.id, reason },
                    });
                });
            }
            ClientMsg::RemoteInput(r) => {
                let done = if manager.phone_remote() { manager.remote_input(&r) } else { Err(kaava_ipc::RemoteRefusal::Off) };
                if done.is_ok() {
                    self.recorded(kaava_ipc::RemoteAct::Typed, r.session_id, None);
                }
                self.backlog.send(match done {
                    Ok(()) => ServerMsg::RemoteInputOk { id: r.id },
                    Err(reason) => ServerMsg::RemoteInputRefused { id: r.id, reason },
                });
            }
            // The radar's Isolate (its plan, Task 7): the preview reads the brief (a blocking read);
            // Isolate starts a tab, under the spawn guard as every spawn is.
            ClientMsg::IsolateCheck { session_id } => {
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let reply = tokio::task::spawn_blocking(move || manager.isolate_check(session_id)).await;
                    backlog.send(reply.unwrap_or_else(|e| ServerMsg::Error { message: format!("isolate check failed: {e}") }));
                });
            }
            ClientMsg::Isolate { session_id, plan_id, prompt } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let sink = Arc::clone(&backlog);
                    let done = tokio::task::spawn_blocking(move || manager.isolate(session_id, &plan_id, &prompt, &sink)).await;
                    drop(guard);
                    match done {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => _ = backlog.send(ServerMsg::Error { message: format!("{e:#}") }),
                        Err(e) => _ = backlog.send(ServerMsg::Error { message: format!("isolate failed: {e}") }),
                    }
                });
            }
            // The timelines' switches (the review cards plan, RV10; timeline/): read and set on the
            // state thread; the frame writer checks them again at each write.
            ClientMsg::TimelineKeeps { path } => self.timeline_keeps(path, None)?,
            ClientMsg::SetTimelineKeeps { path, agents, shells } => self.timeline_keeps(path, Some((agents, shells)))?,
            // The Windows notification's shortcut (FEATURE_OS_NOTIFY; notify/shortcut.rs): read, or
            // made or removed on the user's click, on a blocking thread (COM, a file).
            ClientMsg::OsNotifyStatus { identifier } => self.os_notify(identifier, None)?,
            ClientMsg::OsNotifyShortcut { identifier, create } => self.os_notify(identifier, Some(create))?,
            // Project binders (their plan, §4; FEATURE_BINDERS; binders/hub.rs): the record is
            // the state thread's, so each request waits on a blocking thread, never this one.
            ClientMsg::WatchBinders => self.binders()?.watch(&self.backlog),
            ClientMsg::SaveBinder { id, name, roots, primary, take } => {
                let req = crate::binders::store::SaveRequest { id, name, roots, primary, take };
                self.binders_reply(move |b| Some(b.save(req)))?;
            }
            ClientMsg::SetBinderOpen { id, open } => {
                let client = self.client.clone().unwrap_or_else(|| "desktop".into());
                let manager = Arc::clone(manager);
                // Closing saves the screens first (§2.6): the binder's latest are kept.
                self.binders_reply(move |b| {
                    Some(b.set_open(&id, open, &client, || {
                        if let Err(e) = manager.flush() {
                            eprintln!("binders: the screens could not be saved before a close: {e:#}");
                        }
                    }))
                })?;
            }
            ClientMsg::MoveTab { session_id, binder_id } => self.binders_reply(move |b| b.move_tab(session_id, &binder_id))?,
            ClientMsg::ForgetBinder { id } => self.binders_reply(move |b| Some(b.forget_binder(&id)))?,
            ClientMsg::WatchWorktrees { binder_id } => {
                let backlog = Arc::clone(&self.backlog);
                self.binders_reply(move |b| Some(b.watch_worktrees(&backlog, &binder_id)))?;
            }
            ClientMsg::UnwatchWorktrees { binder_id } => self.binders()?.unwatch_worktrees(&self.backlog, &binder_id),
            // New project (docs/plans/2026-11-29-new-project.md; FEATURE_PROJECT_CREATE): the folder,
            // `git init` in it when asked (the one mutating git call, git.rs `init_new_project`),
            // the files, then the binder, all off the runtime; recorded in `project_creates`.
            ClientMsg::ProjectCreate { parent, name, init_git, files } => self.project_create(crate::project_new::Request { parent, name, init_git, files })?,
            ClientMsg::Flush => {
                self.store()?;
                let (manager, backlog) = (Arc::clone(manager), Arc::clone(&self.backlog));
                tokio::spawn(async move {
                    let reply = match tokio::task::spawn_blocking(move || manager.flush()).await {
                        Ok(Ok(_)) => ServerMsg::Flushed,
                        Ok(Err(e)) => ServerMsg::Error { message: format!("flush failed: {e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("flush failed: {e}") },
                    };
                    backlog.send(reply);
                });
            }
        }
        Ok(())
    }

    /// This connection's key among Peek's (one per connection: its backlog's address).
    fn peek_key(&self) -> usize {
        Arc::as_ptr(&self.backlog) as usize
    }

    /// Where this connection's view goes: its backlog as it is (one view is out at a time).
    fn view_sink(&self) -> crate::peek::Sink {
        let backlog = Arc::clone(&self.backlog);
        crate::peek::Sink::new(self.peek_key(), move |m| backlog.send(m))
    }

    /// Where this connection's peek frames go: its backlog, a newer frame of a session in place
    /// of one still queued (a client that reads slowly holds one per peek at most).
    fn peek_sink(&self) -> crate::peek::Sink {
        let backlog = Arc::clone(&self.backlog);
        crate::peek::Sink::new(self.peek_key(), move |m| {
            let ServerMsg::Peek { session_id, .. } = m else { return backlog.send(m) };
            backlog.send_replacing(m, |q| matches!(q, ServerMsg::Peek { session_id: s, .. } if *s == session_id))
        })
    }

    /// The state database, for a persistence message: an error if it is not open.
    /// `f`'s reply to this connection, `f` run off the runtime (it reads files or starts processes).
    fn blocking(&self, f: impl FnOnce(Arc<SessionManager>) -> ServerMsg + Send + 'static) {
        let (manager, backlog) = (Arc::clone(&self.shared.manager), Arc::clone(&self.backlog));
        tokio::spawn(async move {
            let reply = tokio::task::spawn_blocking(move || f(manager)).await;
            backlog.send(reply.unwrap_or_else(|e| ServerMsg::Error { message: format!("playbooks failed: {e}") }));
        });
    }

    /// The Windows notification's state for the desktop `identifier` (kept as its toasts'
    /// AppUserModelID), after making (`Some(true)`) or removing (`Some(false)`) its shortcut.
    fn os_notify(&self, identifier: String, change: Option<bool>) -> Result<()> {
        use crate::notify::shortcut;
        let toasts = Arc::clone(self.shared.toasts.as_ref().ok_or_else(|| anyhow!("Windows notifications aren't available from this supervisor"))?);
        if !kaava_ipc::os_notify::identifier_ok(&identifier) {
            bail!("not Kaava's identifier: {identifier:?}");
        }
        let store = Arc::clone(self.store()?);
        let start_menu = self.shared.config.start_menu.clone();
        let backlog = Arc::clone(&self.backlog);
        tokio::spawn(async move {
            if toasts.app_id().as_deref() != Some(identifier.as_str()) {
                toasts.set_app_id(Some(identifier.clone()));
                let id = identifier.clone();
                store.submit(move |db| log_failure("the desktop's identifier", records::set_os_notify_app_id(db, &id)));
            }
            let reply = tokio::task::spawn_blocking(move || {
                let (dir, exe) = match start_menu {
                    Some(d) => d,
                    None => (shortcut::programs_dir().ok_or("the Start menu's folder isn't known")?, shortcut::desktop_exe().ok_or("the desktop exe isn't known")?),
                };
                let plan = shortcut::plan(&dir, &exe, &identifier).ok_or("not Kaava's identifier")?;
                let message = match change {
                    Some(true) => shortcut::create(&plan).err(),
                    Some(false) => shortcut::remove(&plan).err(),
                    None => None,
                };
                Ok::<_, &str>(ServerMsg::OsNotify { on: toasts.on(), shortcut: shortcut::status(&plan), message })
            })
            .await;
            backlog.send(match reply {
                Ok(Ok(m)) => m,
                Ok(Err(e)) => ServerMsg::Error { message: format!("os_notify: {e}") },
                Err(e) => ServerMsg::Error { message: format!("os_notify failed: {e}") },
            });
        });
        Ok(())
    }

    /// The ACP hub, made at the first ACP message (AX12).
    fn acp(&self) -> Arc<crate::agents::acp::hub::Hub> {
        let manager = &self.shared.manager;
        Arc::clone(self.shared.acp.get_or_init(|| {
            let m = Arc::downgrade(manager);
            crate::agents::acp::hub::Hub::new(crate::agents::acp::hub::Ports {
                store: manager.store().cloned(),
                radar: Arc::downgrade(manager.radar()),
                checks: Arc::downgrade(manager.checks()),
                runtime: tokio::runtime::Handle::current(),
                next_id: Arc::new(move || m.upgrade().map_or(0, |m| m.next_session_id())),
            })
        }))
    }

    /// Where an ACP act's later replies go: this connection, while it lasts.
    fn acp_reply(&self) -> crate::agents::acp::session::Reply {
        let b = Arc::downgrade(&self.backlog);
        Arc::new(move |m| {
            if let Some(b) = b.upgrade() {
                b.send(m);
            }
        })
    }

    fn acp_refused(&self, id: SessionId, op: &str, reason: kaava_ipc::acp::AcpActRefusal) {
        self.backlog.send(ServerMsg::AcpActRefused { id, op: op.into(), reason });
    }

    fn store(&self) -> Result<&Arc<crate::state::Store>> {
        self.shared.manager.store().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))
    }

    /// The inbox, the image reads and Capture (only with `state.db`).
    fn mockups(&self) -> Result<Arc<crate::mockups::Hub>> {
        self.shared.mockups.clone().ok_or_else(|| anyhow!("the inbox needs the state database, which is not open"))
    }

    /// The push channels (only with `state.db`: their settings and keys live there).
    /// Pairing (phone_pair.rs), only with `state.db`.
    fn pairing(&self) -> Result<&Arc<crate::phone_pair::Hub>> {
        self.shared.pairing.as_ref().ok_or_else(|| anyhow!("pairing is not available: the state database is not open"))
    }

    fn phone_push(&self) -> Result<&Arc<crate::phone_push::Hub>> {
        self.shared.phone_push.as_ref().ok_or_else(|| anyhow!("web push is not available: the state database is not open"))
    }

    fn push(&self) -> Result<&Arc<crate::notify::Push>> {
        self.shared.push.as_ref().ok_or_else(|| anyhow!("push channels are not available: the state database is not open"))
    }

    /// Runs a push message's work, then answers `push_refused` if it changed nothing (its own
    /// `push_channels` reaches the watchers either way).
    fn push_reply<F, Fut>(&self, kind: kaava_ipc::PushKind, work: F) -> Result<()>
    where
        F: FnOnce(Arc<crate::notify::Push>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<(), String>> + Send + 'static,
    {
        let (push, backlog) = (Arc::clone(self.push()?), Arc::clone(&self.backlog));
        push.watch(&backlog);
        tokio::spawn(async move {
            if let Err(message) = work(push).await {
                backlog.send(ServerMsg::PushRefused { kind, message });
            }
        });
        Ok(())
    }

    /// `start_options`: answered now (off the runtime: the Resume checks read Claude's folder), and
    /// again on each change of the setting while the connection lasts.
    fn start_options(&self) {
        self.shared.starts.watch(&self.backlog);
        let (manager, backlog) = (Arc::clone(&self.shared.manager), Arc::clone(&self.backlog));
        tokio::spawn(async move {
            if let Ok(m) = tokio::task::spawn_blocking(move || crate::phone_start::options(&manager)).await {
                backlog.send(m);
            }
        });
    }

    /// The setting changed: fresh options to every connection that asked.
    fn start_options_to_watchers(&self) {
        let watchers = self.shared.starts.watchers();
        if watchers.is_empty() {
            return;
        }
        let manager = Arc::clone(&self.shared.manager);
        tokio::spawn(async move {
            if let Ok(m) = tokio::task::spawn_blocking(move || crate::phone_start::options(&manager)).await {
                for b in watchers {
                    b.send(m.clone());
                }
            }
        });
    }

    /// A start from the phone: the bridge's role only (`role_allows` has checked its device), under
    /// a spawn's guard, off the runtime. The reply to this connection; a tab started, to every desktop.
    fn phone_start(&self, work: impl FnOnce(&SessionManager, &crate::phone_start::Limiter, u64) -> ServerMsg + Send + 'static) -> Result<()> {
        if self.role != Some(kaava_ipc::Role::Bridge) {
            bail!("a start from the phone comes through the bridge only");
        }
        let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
        let (shared, backlog) = (Arc::clone(&self.shared), Arc::clone(&self.backlog));
        tokio::spawn(async move {
            let s = Arc::clone(&shared);
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let reply = tokio::task::spawn_blocking(move || work(&s.manager, &s.starts.limiter, now)).await;
            drop(guard);
            let reply = reply.unwrap_or(ServerMsg::StartRefused { reason: kaava_ipc::StartRefusal::Failed, session_id: None, retry_at: None, resume: None });
            if crate::phone_start::started(&reply).is_some() {
                shared.starts.tell_desktops(&reply, &backlog);
            }
            backlog.send(reply);
        });
        Ok(())
    }

    /// This connection's phone did `act` in tab `id`: into the PC's record. Never what was typed.
    fn recorded(&self, act: kaava_ipc::RemoteAct, id: SessionId, title: Option<String>) {
        let Some(phone) = &self.device else { return };
        record(&self.shared, act, &phone.name, id, title);
    }

    /// `task_see` (Kaava Remote): what task `id` of the desktop's list changed, read from its copy now.
    /// The phone names a number: the copy's folder is the desktop's word, and [`crate::task_copy::look`]
    /// opens none but a task's. One at a time for each phone, as each reads the whole copy.
    fn task_see(&self, id: u64) {
        let not = |why: &str, gone| ServerMsg::TaskSeen { task: id, changes: None, why: Some(why.into()), gone };
        if !self.shared.manager.phone_remote() {
            _ = self.backlog.send(ServerMsg::RemoteOff);
            return;
        }
        let Some(copy) = self.shared.desk.copy_of(id) else {
            _ = self.backlog.send(not("The PC has no copy for this task", false));
            return;
        };
        let Ok(one) = Arc::clone(&self.seeing).try_lock_owned() else {
            _ = self.backlog.send(not("Another task is still being read. Try again in a moment", false));
            return;
        };
        self.task_reply(move |manager| {
            let _one = one;
            let looked = data_dir(manager).map_err(|e| crate::task_copy::Not::from(format!("{e:#}"))).and_then(|d| crate::task_copy::look(&d, &copy, true));
            match looked {
                Ok(c) => ServerMsg::TaskSeen { task: id, changes: Some(Box::new(crate::task_copy::for_phone(c))), why: None, gone: false },
                Err(n) => {
                    // Whole only here: it can hold a folder.
                    eprintln!("task: a phone was not told what one changed: {}", n.why);
                    ServerMsg::TaskSeen { task: id, changes: None, why: Some(if n.gone { "Its copy is gone from the PC".into() } else { crate::task_copy::why_for_phone(&n.why) }), gone: n.gone }
                }
            }
        });
    }

    /// `task_give` (Kaava Remote): the words checked as for the desktop's own task, then the desktop
    /// is asked ([`crate::desk::Desk::give`]).
    fn task_give(&self, id: String, lead: SessionId, agent: &str, text: &str) {
        use kaava_ipc::RemoteRefusal as No;
        let no = |id: String, why| ServerMsg::TaskGiven { id, task: None, refused: Some(why) };
        let id_ok = !id.is_empty() && id.len() <= kaava_ipc::MAX_REMOTE_ID && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        let plain = !text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
        let answer = if !self.shared.manager.phone_remote() {
            Some(no(id, No::Off))
        } else if !id_ok {
            // Not said back: it is no id.
            Some(no(String::new(), No::Bad))
        } else if !plain || !kaava_ipc::review_ask_ok(text) {
            Some(no(id, No::Bad))
        } else {
            self.shared.desk.give(&self.backlog, self.device.clone(), &id, crate::desk::Gift { lead, agent, text }, std::time::Instant::now())
        };
        if let Some(m) = answer {
            _ = self.backlog.send(m);
        }
    }

    /// `remote_start` (Kaava Remote): a tab in one of the desktop's projects, by its id: the program a
    /// desktop's new tab runs, in the folder the desktop said, and no argument.
    fn remote_start(&self, id: String, project: String, kind: kaava_ipc::RemoteKind, cols: u16, rows: u16) -> Result<()> {
        use kaava_ipc::{Program, RemoteKind, RemoteRefusal as No};
        let folder = if self.shared.manager.phone_remote() { self.shared.desk.start_in(&project, std::time::Instant::now()) } else { Err(No::Off) };
        let folder = match folder {
            Ok(folder) => folder,
            Err(reason) => {
                self.backlog.send(ServerMsg::RemoteStartRefused { id, reason });
                return Ok(());
            }
        };
        let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
        let (shared, backlog) = (Arc::clone(&self.shared), Arc::clone(&self.backlog));
        let phone = self.device.as_ref().map(|d| d.name.clone());
        tokio::task::spawn_blocking(move || {
            let m = &shared.manager;
            let (least_cols, least_rows) = kaava_ipc::MIN_PHONE_SIZE;
            let (cols, rows) = (cols.max(least_cols), rows.max(least_rows));
            let start = || {
                let chosen = m.choose_profile(None, folder.as_deref())?;
                if let RemoteKind::Agent(id) = &kind {
                    let agent = crate::agents::adapter(id).ok_or_else(|| anyhow!("no agent {id:?}"))?;
                    let (spec, keys) = programs::agent_spec_profiled(agent, folder.clone(), cols, rows, chosen.as_ref(), &m.secrets()).map_err(|e| anyhow!(e))?;
                    return m.spawn_agent(agent, spec, crate::profiles::Launch::new(chosen.as_ref(), keys));
                }
                let program = if kind == RemoteKind::Claude { Program::Claude } else { Program::Shell };
                let model = if program == Program::Claude { m.project_model_vars(folder.as_deref()) } else { Vec::new() };
                let (mut spec, keys) = programs::spawn_spec_profiled(program, folder.clone(), cols, rows, chosen.as_ref(), &m.secrets()).map_err(|e| anyhow!(e))?;
                crate::project_model::apply(&mut spec, &model);
                if program == Program::Shell {
                    programs::hook_shell(&mut spec);
                }
                m.spawn_with(program, spec, crate::profiles::Launch::new(chosen.as_ref(), keys))
            };
            let started = start();
            drop(guard);
            backlog.send(match started {
                Ok(session) => {
                    if let Some(phone) = &phone {
                        record(&shared, kaava_ipc::RemoteAct::Started, phone, session.session_id, Some(session.title.clone()));
                    }
                    let m = ServerMsg::RemoteStarted { id, project, session: Box::new(session) };
                    shared.desk.tell_desktops(&m);
                    m
                }
                Err(e) => {
                    eprintln!("a tab asked for by the phone did not start: {e:#}");
                    ServerMsg::RemoteStartRefused { id, reason: No::Failed }
                }
            });
        });
        Ok(())
    }

    /// `watch_triggers`: once per connection; dropped with it.
    fn watch_triggers(&self) {
        let mut w = self.shared.trigger_watch.lock().unwrap();
        w.retain(|(b, _)| b.strong_count() > 0);
        if w.iter().any(|(b, _)| std::ptr::eq(b.as_ptr(), Arc::as_ptr(&self.backlog))) {
            return;
        }
        let b = Arc::downgrade(&self.backlog);
        let sink: crate::notify::triggers::Sink = Arc::new(move |t| b.upgrade().is_some_and(|b| b.send(ServerMsg::Trigger { session_id: t.session_id, kind: t.kind, at: t.at })));
        let token = crate::notify::Host::watch_triggers(&*self.shared.manager, sink);
        w.push((Arc::downgrade(&self.backlog), token));
    }

    /// Runs a `profiles` message's work on the blocking pool (it waits for the state thread, and
    /// DPAPI) and sends its replies in order. Refused without `state.db`.
    fn profiles_reply(&self, work: impl FnOnce(&Arc<crate::state::Store>, &std::collections::HashMap<String, u32>) -> Result<Vec<ServerMsg>> + Send + 'static) -> Result<()> {
        let store = Arc::clone(self.store()?);
        let (manager, backlog) = (Arc::clone(&self.shared.manager), Arc::clone(&self.backlog));
        tokio::spawn(async move {
            let done = tokio::task::spawn_blocking(move || work(&store, &manager.profile_use())).await;
            let replies = match done {
                Ok(Ok(replies)) => replies,
                Ok(Err(e)) => vec![ServerMsg::Error { message: format!("profiles: {e:#}") }],
                Err(e) => vec![ServerMsg::Error { message: format!("profiles: {e}") }],
            };
            for m in replies {
                backlog.send(m);
            }
        });
        Ok(())
    }

    /// Works on a task's copy off this thread (git runs there, for as long as it takes), and sends its
    /// answer to this connection.
    fn task_reply(&self, f: impl FnOnce(&SessionManager) -> ServerMsg + Send + 'static) {
        let (manager, backlog) = (Arc::clone(&self.shared.manager), Arc::clone(&self.backlog));
        tokio::task::spawn_blocking(move || _ = backlog.send(f(&manager)));
    }

    /// `project_create`: [`crate::project_new::create`] on a blocking thread, then the new folder
    /// saved as a binder (the binders' own save), the create recorded, and the reply sent.
    fn project_create(&self, req: crate::project_new::Request) -> Result<()> {
        let (hub, backlog, store) = (Arc::clone(self.binders()?), Arc::clone(&self.backlog), Arc::clone(self.store()?));
        tokio::task::spawn_blocking(move || {
            let state_dir = store.exec(|db| Ok(db.path().parent().map(std::path::Path::to_path_buf))).ok().flatten();
            let kaava = crate::project_new::kaava_data(state_dir.as_deref());
            let today = crate::project_new::today(store.exec(|db| Ok(db.now_ms())).unwrap_or(0));
            let asked = std::path::Path::new(&req.parent).join(&req.name).to_string_lossy().into_owned();
            let reply = match crate::project_new::create(&req, &kaava, &today) {
                Ok(made) => {
                    let path = made.path.to_string_lossy().into_owned();
                    let saved = hub.save(crate::binders::store::SaveRequest { id: None, name: Some(req.name.clone()), roots: vec![path.clone()], primary: None, take: false });
                    let n = made.files.len();
                    match saved {
                        ServerMsg::BinderSaved { id } => {
                            record_create(&store, &path, made.git, n, "created");
                            ServerMsg::ProjectCreated { path, git: made.git, binder_id: Some(id), files: made.files }
                        }
                        other => {
                            record_create(&store, &path, made.git, n, "incomplete");
                            eprintln!("project_create: the new folder was not added as a project: {other:?}");
                            ServerMsg::ProjectCreateRefused { reason: kaava_ipc::new_project::CreateRefusal::Incomplete, path: Some(path), detail: Some("the folder was made, but it couldn't be added as a project: add it from the projects menu".into()) }
                        }
                    }
                }
                Err(r) => {
                    let word = serde_json::to_value(r.reason).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
                    record_create(&store, r.path.as_deref().unwrap_or(&asked), false, 0, &word);
                    ServerMsg::ProjectCreateRefused { reason: r.reason, path: r.path, detail: r.detail }
                }
            };
            backlog.send(reply);
        });
        Ok(())
    }

    /// The binders' hub (project binders: only with `state.db`).
    fn binders(&self) -> Result<&Arc<crate::binders::hub::Hub>> {
        self.shared.binders.as_ref().ok_or_else(|| anyhow!("binders are not available: the state database is not open"))
    }

    /// Runs `f` on a blocking thread (it waits on the state thread) and sends its reply, if any,
    /// to this connection.
    fn binders_reply(&self, f: impl FnOnce(&crate::binders::hub::Hub) -> Option<ServerMsg> + Send + 'static) -> Result<()> {
        let (hub, backlog) = (Arc::clone(self.binders()?), Arc::clone(&self.backlog));
        tokio::task::spawn_blocking(move || {
            if let Some(reply) = f(&hub) {
                backlog.send(reply);
            }
        });
        Ok(())
    }

    /// `timeline_keeps` (`set`: `set_timeline_keeps` first): answered with the project's switches
    /// and the timelines' size, from the state thread.
    fn timeline_keeps(&self, path: String, set: Option<(bool, bool)>) -> Result<()> {
        let store = Arc::clone(self.store()?);
        let backlog = Arc::clone(&self.backlog);
        tokio::spawn(async move {
            let reply = match store.exec_async(move |db| crate::timeline::keeps(db, path, set)).await {
                Ok(m) => m,
                Err(e) => ServerMsg::Error { message: format!("timeline_keeps: {e:#}") },
            };
            backlog.send(reply);
        });
        Ok(())
    }

    /// The client no longer shows the session (attaching it, hidden, if it is not attached): see
    /// [`SessionManager::pause`]. A hidden session stays hidden; an ended one that is attached
    /// stays as it is (nothing more comes).
    fn pause(&mut self, id: SessionId) -> Result<()> {
        let live = match self.attached.get(&id) {
            Some(Slot::Hidden(_)) => return Ok(()),
            Some(Slot::Live(lane)) => Some(Arc::clone(lane)),
            Some(Slot::Resync) | None => None,
        };
        self.resync.retain(|p| p.id != id);
        match self.shared.manager.pause(id, &self.backlog, live.as_ref()) {
            Ok(Some(hidden)) => {
                self.attached.insert(id, Slot::Hidden(hidden));
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(e) => {
                // Removed while attached (only an exited session is): let go of it.
                if let Some(lane) = live {
                    self.backlog.close(&lane);
                }
                self.attached.remove(&id);
                Err(e)
            }
        }
    }

    /// Shows a hidden session again, caught up atomically (see [`SessionManager::resume`]);
    /// attaches one that is not attached; leaves one that streams (or waits for a resync) alone.
    fn resume(&mut self, id: SessionId) -> Result<()> {
        match self.attached.get(&id) {
            Some(Slot::Live(_) | Slot::Resync) => Ok(()),
            Some(Slot::Hidden(_)) if self.shared.manager.restored_frame_needed(id) => {
                self.prepare(id, true);
                Ok(())
            }
            Some(Slot::Hidden(hidden)) => match self.shared.manager.resume(id, &self.backlog, &Arc::clone(hidden)) {
                Ok(lane) => {
                    self.attached.insert(id, Slot::Live(lane));
                    Ok(())
                }
                Err(e) => {
                    self.attached.remove(&id);
                    Err(e)
                }
            },
            None => self.attach(id),
        }
    }

    /// Queues `Attached`, the replay, and `Exited` if the session has ended, then the live stream:
    /// snapshot and subscription are taken together, so nothing is lost or repeated. A restored
    /// session's saved screen is opened first, off the runtime ([`Self::prepare`]): it waits for
    /// the state thread, which may be busy (an expiry, a flush).
    fn attach(&mut self, id: SessionId) -> Result<()> {
        if self.shared.manager.restored_frame_needed(id) {
            self.prepare(id, false);
            return Ok(());
        }
        let lane = self.shared.manager.attach_bounded(id, &self.backlog)?;
        self.attached.insert(id, Slot::Live(lane));
        Ok(())
    }

    /// Opens restored session `id`'s saved screen on the blocking pool, then attaches (or resumes)
    /// it from the reader loop ([`Self::prepared`]). Once per session at a time.
    fn prepare(&mut self, id: SessionId, resume: bool) {
        if self.preparing.insert(id, resume).is_some() {
            return;
        }
        let (manager, tx) = (Arc::clone(&self.shared.manager), self.prepared_tx.clone());
        tokio::spawn(async move {
            let _ = tokio::task::spawn_blocking(move || manager.prepare_restored(id)).await;
            let _ = tx.send(id);
        });
    }

    /// Session `id`'s saved screen is open: attach (or resume) it, unless it was detached meanwhile.
    fn prepared(&mut self, id: SessionId) {
        let Some(resume) = self.preparing.remove(&id) else { return };
        let done = if resume {
            self.resume(id)
        } else {
            self.shared.manager.attach_bounded(id, &self.backlog).map(|lane| {
                self.attached.insert(id, Slot::Live(lane));
            })
        };
        if let Err(e) = done {
            self.backlog.send(ServerMsg::Error { message: format!("{e:#}") });
        }
    }

    /// Stops the session's stream to this connection; what it still has queued is dropped.
    fn detach(&mut self, id: SessionId) {
        self.preparing.remove(&id);
        match self.attached.remove(&id) {
            Some(Slot::Live(lane)) => {
                self.backlog.close(&lane);
                self.shared.manager.detach(id, lane.id());
            }
            Some(Slot::Hidden(hidden)) => self.shared.manager.detach_hidden(id, &hidden),
            Some(Slot::Resync) | None => {}
        }
        self.resync.retain(|p| p.id != id);
    }

    /// The backlog overran `lane`. If that is still the session's attachment here (not detached or
    /// replaced meanwhile), resync it once the queue has drained.
    fn overrun(&mut self, lane: &Arc<Lane>) {
        let id = lane.session();
        // Whatever became of it since, its unwritten queries are answered now (see `Lane`), and
        // a hidden attachment streaming in it is held.
        self.shared.manager.lane_dropped(id, lane);
        if let Some(Slot::Live(current)) = self.attached.get(&id)
            && Arc::ptr_eq(current, lane)
        {
            self.attached.insert(id, Slot::Resync);
            let seen = self.shared.manager.output_bytes(id).unwrap_or(0);
            self.resync.push_back(Overrun::new(id, seen, tokio::time::Instant::now()));
        }
    }

    /// Whether an overrun session is resynced as soon as the queue has drained: the visible one
    /// always, a hidden one once it has quietened (see [`RESYNC_QUIET_BYTES`]), and any session of
    /// a client that does not say which it shows.
    fn may_resync(&self, p: &Overrun) -> bool {
        p.quiet || !self.backlog.focus_known() || self.backlog.primary() == Some(p.id)
    }

    /// Notes which deferred sessions have quietened since the last check.
    fn check_quiet(&mut self) {
        let now = tokio::time::Instant::now();
        for p in &mut self.resync {
            p.check(self.shared.manager.output_bytes(p.id), now);
        }
    }

    /// Resyncs the next overrun session that may be (the visible one first); the rest wait until
    /// its replay has drained too.
    fn resync_next(&mut self) {
        let primary = self.backlog.primary();
        let next = self.resync.iter().position(|p| Some(p.id) == primary).or_else(|| self.resync.iter().position(|p| self.may_resync(p)));
        let Some(id) = next.and_then(|at| self.resync.remove(at)).map(|p| p.id) else { return };
        if !matches!(self.attached.get(&id), Some(Slot::Resync)) {
            return; // re-attached meanwhile
        }
        if self.attach(id).is_err() {
            // Removed while its stream was cut: it had exited (only an exited session is
            // removed), and that `Exited` was among the output dropped. Report it now.
            self.attached.remove(&id);
            self.backlog.send(ServerMsg::Exited { session_id: id, exit_code: None, killed: false });
        }
    }
}

/// Kaava's own data folder: the state database's, else where it would be (`KAAVA_STATE_DIR`, or the
/// user's). Never the user's own in a test.
fn data_dir(manager: &SessionManager) -> Result<std::path::PathBuf> {
    let open = manager.store().and_then(|s| s.exec(|db| Ok(db.path().parent().map(std::path::Path::to_path_buf))).ok().flatten());
    let dir = match open {
        Some(d) => d,
        None => kaava_ipc::paths::state_dir()?,
    };
    crate::state::guard::check_state_dir(&dir)?;
    Ok(dir)
}

/// Logs a state write that failed on the state thread: what it was, and the error.
/// What an ACP start (or a list's probe) starts: the agent of `agent` (Kaava's table, or the custom
/// command `command`) in folder `cwd`, with launch profile `profile`: its environment the tab's, its
/// program found there, its arguments built by `agents::acp::launch` alone.
fn acp_launch(
    manager: &SessionManager,
    agent: &str,
    cwd: &str,
    profile: Option<&str>,
    command: Option<&kaava_ipc::ShellCommand>,
    label: Option<String>,
) -> std::result::Result<crate::agents::acp::hub::Start, (kaava_ipc::acp::AcpStartRefusal, Option<String>)> {
    use crate::agents::acp::{known, launch};
    use kaava_ipc::acp::{ACP_CUSTOM, AcpStartRefusal as R};
    let known = match (agent, command) {
        (ACP_CUSTOM, Some(c)) => {
            kaava_ipc::shell::check(c).map_err(|e| (R::BadCommand, Some(e.to_string())))?;
            None
        }
        (ACP_CUSTOM, None) => return Err((R::UnknownAgent, Some("a custom ACP command needs its program".into()))),
        (_, Some(_)) => return Err((R::BadCommand, Some("a known agent starts as Kaava's table says: no command".into()))),
        (id, None) => Some(known::find(id).ok_or((R::UnknownAgent, None))?),
    };
    let folder = std::path::Path::new(cwd.trim());
    if !folder.is_absolute() || !folder.is_dir() {
        return Err((R::BadFolder, Some(format!("not a folder: {cwd}"))));
    }
    let chosen = manager.choose_profile(profile, Some(cwd)).map_err(|e| (R::Failed, Some(format!("{e:#}"))))?;
    let (dir, env, secrets) = programs::acp_environment(cwd, chosen.as_ref(), &manager.secrets()).map_err(|e| (R::BadFolder, Some(e)))?;
    let (exe, args, label) = match (known, command) {
        (Some(k), _) => {
            let r = known::resolve(k, &env).map_err(|e| (R::NotInstalled, Some(e)))?;
            (r.exe, launch::argv(r.lead, launch::acp_args(k.key).unwrap_or_default()), k.label.to_owned())
        }
        (None, Some(c)) => {
            let exe = known::resolve_custom(c, &env).map_err(|e| (R::BadCommand, Some(e)))?;
            let name = label.map(|l| l.trim().chars().filter(|c| !c.is_control()).take(64).collect::<String>()).filter(|l| !l.is_empty()).unwrap_or_else(|| programs::command_label(&exe));
            (exe, launch::custom_args(c), name)
        }
        (None, None) => return Err((R::UnknownAgent, None)),
    };
    Ok(crate::agents::acp::hub::Start {
        agent: agent.to_owned(),
        label,
        cwd: cwd.trim().to_owned(),
        profile: chosen.map(|p| p.id),
        row: None,
        open: crate::agents::acp::session::Open::New,
        spec: crate::agents::acp::process::Spec { exe, args, cwd: dir, env },
        secrets,
    })
}

/// Resumes the ACP session of `state.db`'s row `row`, by its conversation's id (never "the latest
/// one"): `session/load` if its agent advertises it, else `session/resume`, else refused.
fn acp_resume(manager: &SessionManager, hub: &Arc<crate::agents::acp::hub::Hub>, row: i64) -> std::result::Result<kaava_ipc::acp::AcpInfo, (String, kaava_ipc::acp::AcpStartRefusal, Option<String>)> {
    use kaava_ipc::acp::AcpStartRefusal as R;
    let Some(r) = hub.row(row) else { return Err((String::new(), R::NotResumable, Some("no such ACP session".into()))) };
    let refuse = |why: &str| (r.agent.clone(), R::NotResumable, Some(why.to_owned()));
    if hub.row_live(row) {
        return Err(refuse("it is open already"));
    }
    let Some(conv) = r.conv_id.clone() else { return Err(refuse("its conversation never opened")) };
    if r.resume.is_none() {
        return Err(refuse("its agent offers neither session/load nor session/resume"));
    }
    if r.agent == kaava_ipc::acp::ACP_CUSTOM {
        return Err(refuse("a custom command's conversation is resumed from its own tab"));
    }
    let mut start = acp_launch(manager, &r.agent, &r.cwd, r.profile.as_deref(), None, None).map_err(|(reason, detail)| (r.agent.clone(), reason, detail))?;
    start.row = Some(row);
    start.open = crate::agents::acp::session::Open::Continue(conv);
    hub.start(start).map_err(|(reason, detail)| (r.agent.clone(), reason, Some(detail)))
}

/// Phone `phone` did `act` in tab `id`: told to the desktops, and kept.
fn record(shared: &Shared, act: kaava_ipc::RemoteAct, phone: &str, id: SessionId, title: Option<String>) {
    keep(shared, shared.desk.did(act, phone, id, title, crate::agents::claude::clock::now_ms()));
}

/// An entry of the phones' record, saved.
fn keep(shared: &Shared, did: kaava_ipc::RemoteDid) {
    if let Some(store) = shared.manager.store() {
        store.submit(move |db| log_failure("what a phone did", crate::phone_log::save(db, &did)));
    }
}

fn log_failure(what: &str, r: Result<()>) {
    if let Err(e) = r {
        eprintln!("state.db: could not save {what}: {e:#}");
    }
}

/// Owns the socket: sends what the backlog holds as soon as it holds anything, and releases each
/// batch's bytes once written. An idle connection's lone keystroke echo is never held back; output
/// that queued up while the previous write was in progress (a slow client, a flood) goes out
/// merged (see [`crate::backlog`]).
pub async fn write_loop<S>(backlog: Arc<Backlog>, mut sink: S)
where
    S: Sink<Message> + Unpin,
{
    while let Some(batch) = backlog.next().await {
        let mut ok = true;
        for m in batch.messages {
            if sink.feed(m).await.is_err() {
                ok = false;
                break;
            }
        }
        ok = ok && sink.flush().await.is_ok();
        backlog.release(batch.taken);
        if !ok {
            backlog.abandon();
            return;
        }
    }
    let _ = sink.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Chunk, Event};
    use kaava_ipc::{Program, SessionInfo, decode_output, encode_output};
    use tokio::sync::mpsc::UnboundedReceiver;

    /// Found 2026-12-28: a spawn sent with its id waits for none before it, and none waits for it;
    /// those without one keep their order.
    #[tokio::test(start_paused = true)]
    async fn an_answer_with_its_id_waits_for_no_other() {
        let backlog = Backlog::new(1 << 20, 1 << 16);
        let error = |m: &str| [ServerMsg::Error { message: m.into() }];
        let mut line = InOrder { req: Some(1), ..InOrder::default() };
        let slow = line.turn();
        line.req = Some(2);
        let at = tokio::time::Instant::now();
        line.turn().send(&backlog, error("second")).await;
        line.req = None;
        let (old, older) = (line.turn(), line.turn());
        old.send(&backlog, error("old")).await;
        assert_eq!(at.elapsed(), Duration::ZERO, "held back by a copy still being made");
        slow.send(&backlog, error("first")).await;
        older.send(&backlog, error("older")).await;
        // Without an id: in order, as ever.
        let (before, after) = (line.turn(), line.turn());
        assert!(tokio::time::timeout(Duration::from_secs(1), after.send(&backlog, error("too soon"))).await.is_err());
        drop(before);
    }

    /// Frames as (session, payload) for output, or the JSON text for control messages.
    fn shown(ms: Vec<Message>) -> Vec<String> {
        ms.into_iter()
            .map(|m| match m {
                Message::Binary(b) => {
                    let (id, data) = decode_output(&b).unwrap();
                    format!("{id}:{}", String::from_utf8_lossy(data))
                }
                Message::Text(t) => t.as_str().to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn backlog() -> Arc<Backlog> {
        Arc::new(Backlog::new(1 << 20, 1 << 10))
    }

    /// A lane of live session `id` in `backlog`, starting with its `Attached` and empty replay.
    fn opened(backlog: &Backlog, id: u32) -> Arc<Lane> {
        let lane = Lane::new(u64::from(id), id);
        let info = SessionInfo { session_id: id, title: format!("S{id:02}"), program: Program::Shell, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None };
        backlog.open(&lane, info, 0, encode_output(id, b""));
        lane
    }

    const ATTACHED_1: &str = r#"{"type":"attached","session":{"session_id":1,"title":"S01","program":"shell","alive":true,"exit_code":null},"kitty_flags":0}"#;

    fn out(backlog: &Backlog, lane: &Lane, s: &str) {
        assert!(backlog.push(lane, &Event::Output(lane.session(), Chunk::new(lane.session(), s.as_bytes()))));
    }

    #[test]
    fn tokens_are_long_hex_and_unique() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 64, "{a}");
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()), "{a}");
        assert_ne!(a, b);
    }

    /// 244 random bits: every hex digit varies across tokens except the two UUID version digits
    /// (always 4); the two variant digits carry 2 random bits each.
    #[test]
    fn every_token_digit_but_the_uuid_version_is_random() {
        let tokens: Vec<Vec<u8>> = (0..256).map(|_| new_token().into_bytes()).collect();
        for pos in 0..64 {
            let seen: std::collections::BTreeSet<u8> = tokens.iter().map(|t| t[pos]).collect();
            match pos % 32 {
                12 => assert_eq!(seen, (*b"4").into(), "version digit at {pos}"),
                16 => assert!(seen.len() > 1 && seen.iter().all(|c| b"89ab".contains(c)), "variant digit at {pos}: {seen:?}"),
                _ => assert!(seen.len() >= 8, "digit {pos} barely varies: {seen:?}"),
            }
        }
    }

    #[test]
    fn token_comparison_needs_an_exact_match() {
        let t = "0123456789abcdef";
        assert!(token_matches(t, t));
        assert!(!token_matches("0123456789abcdeF", t));
        assert!(!token_matches("1123456789abcdef", t));
        assert!(!token_matches("0123456789abcde", t), "a prefix is not a match");
        assert!(!token_matches("0123456789abcdef0", t));
        assert!(!token_matches("", t));
    }

    /// `kitty` only under the bundled OpenConsole (the inbox conhost answers or swallows the
    /// protocol itself); `focus`, `pause`, `snapshot` and `signals` always.
    #[test]
    fn kitty_is_offered_only_under_the_bundled_console_host() {
        let bundled = ConsoleHost::Bundled(std::path::PathBuf::from(r"C:\k"));
        assert_eq!(features(Some(&bundled), false), ["focus", "kitty", "pause", "snapshot", "signals", "agent_link", "worktree", "spy", "spy_batch", "repo", "collisions", "peek", "compose", "plan", "interrupt", "isolate", "triggers", "bridge_role", "remote_link", "agents", "conversations", "resume_in_agent", "hooks", "missions", "result_cards", "turn_cards", "plan_history", "plan_files", "plan_source", "permission_mode", "plan_survey", "plan_find", "agent_teams", "shell_command", "acp", "spawn_req", "spawn_key", "links_told", "phone_remote", "phone_talk", "phone_scroll", "phone_steps", "phone_shells", "phone_tasks", "phone_duo", "phone_photos", "answer_desk", "review_helper", "task", "talk_desk", "sent_runs", "spawn_first"]);
        assert_eq!(features(Some(&ConsoleHost::Inbox("no conpty.dll".into())), false), ["focus", "pause", "snapshot", "signals", "agent_link", "worktree", "spy", "spy_batch", "repo", "collisions", "peek", "compose", "plan", "interrupt", "isolate", "triggers", "bridge_role", "remote_link", "agents", "conversations", "resume_in_agent", "hooks", "missions", "result_cards", "turn_cards", "plan_history", "plan_files", "plan_source", "permission_mode", "plan_survey", "plan_find", "agent_teams", "shell_command", "acp", "spawn_req", "spawn_key", "links_told", "phone_remote", "phone_talk", "phone_scroll", "phone_steps", "phone_shells", "phone_tasks", "phone_duo", "phone_photos", "answer_desk", "review_helper", "task", "talk_desk", "sent_runs", "spawn_first"]);
        assert_eq!(features(None, false), ["focus", "pause", "snapshot", "signals", "agent_link", "worktree", "spy", "spy_batch", "repo", "collisions", "peek", "compose", "plan", "interrupt", "isolate", "triggers", "bridge_role", "remote_link", "agents", "conversations", "resume_in_agent", "hooks", "missions", "result_cards", "turn_cards", "plan_history", "plan_files", "plan_source", "permission_mode", "plan_survey", "plan_find", "agent_teams", "shell_command", "acp", "spawn_req", "spawn_key", "links_told", "phone_remote", "phone_talk", "phone_scroll", "phone_steps", "phone_shells", "phone_tasks", "phone_duo", "phone_photos", "answer_desk", "review_helper", "task", "talk_desk", "sent_runs", "spawn_first"]);
    }

    /// `persist` only while the state database is open: a client would otherwise ask for state
    /// that is not kept.
    #[test]
    fn persist_is_offered_only_with_a_state_database() {
        let bundled = ConsoleHost::Bundled(std::path::PathBuf::from(r"C:\k"));
        // `review` (its marks are rows in the database) with `persist`, and never without it (above);
        // `cos_changes` with `cos` (`mockups` is listed at serve, once its hub opens).
        assert_eq!(features(Some(&bundled), true), ["focus", "kitty", "pause", "snapshot", "signals", "persist", "agent_link", "worktree", "spy", "spy_batch", "repo", "review", "collisions", "peek", "compose", "timeline", "plan", "interrupt", "isolate", "binders", "profiles", "project_model", "agent_files", "triggers", "bridge_role", "remote_link", "agents", "conversations", "resume_in_agent", "hooks", "missions", "result_cards", "turn_cards", "plan_history", "plan_files", "plan_source", "permission_mode", "playbooks", "plan_survey", "plan_find", "agent_teams", "cos", "cos_worktree", "cos_changes", "smart", "shell_command", "acp", "spawn_req", "spawn_key", "links_told", "phone_remote", "phone_talk", "phone_scroll", "phone_steps", "phone_shells", "phone_tasks", "phone_duo", "phone_photos", "answer_desk", "review_helper", "task", "talk_desk", "sent_runs", "spawn_first"]);
        assert_eq!(features(None, true), ["focus", "pause", "snapshot", "signals", "persist", "agent_link", "worktree", "spy", "spy_batch", "repo", "review", "collisions", "peek", "compose", "timeline", "plan", "interrupt", "isolate", "binders", "profiles", "project_model", "agent_files", "triggers", "bridge_role", "remote_link", "agents", "conversations", "resume_in_agent", "hooks", "missions", "result_cards", "turn_cards", "plan_history", "plan_files", "plan_source", "permission_mode", "playbooks", "plan_survey", "plan_find", "agent_teams", "cos", "cos_worktree", "cos_changes", "smart", "shell_command", "acp", "spawn_req", "spawn_key", "links_told", "phone_remote", "phone_talk", "phone_scroll", "phone_steps", "phone_shells", "phone_tasks", "phone_duo", "phone_photos", "answer_desk", "review_helper", "task", "talk_desk", "sent_runs", "spawn_first"]);
    }

    #[test]
    fn only_loopback_addresses_are_served() {
        assert!(check_loopback("127.0.0.1:1".parse().unwrap()).is_ok());
        assert!(check_loopback("[::1]:1".parse().unwrap()).is_ok());
        assert!(check_loopback("0.0.0.0:1".parse().unwrap()).is_err());
        assert!(check_loopback("192.168.1.5:1".parse().unwrap()).is_err());
        assert!(check_loopback("[::]:1".parse().unwrap()).is_err());
        assert!(check_loopback("127.8.9.10:1".parse().unwrap()).is_ok(), "all of 127/8 is loopback");
        assert!(check_loopback("10.0.0.1:1".parse().unwrap()).is_err());
        assert!(check_loopback("[fe80::1]:1".parse().unwrap()).is_err());
        assert!(check_loopback("[::ffff:192.168.1.5]:1".parse().unwrap()).is_err());
    }

    /// A sink that hands every message to a channel; it can be held up to simulate a slow socket.
    fn channel_sink(
        gate: Arc<tokio::sync::Semaphore>,
    ) -> (impl Sink<Message, Error = ()> + Unpin, UnboundedReceiver<Message>) {
        let (tx, rx) = unbounded_channel::<Message>();
        let sink = futures_util::sink::unfold((tx, gate), |(tx, gate), m: Message| async move {
            gate.acquire().await.unwrap().forget();
            tx.send(m).map_err(|_| ())?;
            Ok::<_, ()>((tx, gate))
        });
        (Box::pin(sink), rx)
    }

    /// On a paused clock, any wait the writer adds (a batching delay, a timer) would show up as
    /// time passing; none may.
    #[tokio::test(start_paused = true)]
    async fn a_lone_chunk_is_sent_without_any_time_passing() {
        let gate = Arc::new(tokio::sync::Semaphore::new(1000));
        let (sink, mut sent) = channel_sink(gate);
        let backlog = backlog();
        let lane = opened(&backlog, 1);
        tokio::spawn(write_loop(Arc::clone(&backlog), sink));
        let t0 = tokio::time::Instant::now();
        assert_eq!(shown(vec![sent.recv().await.unwrap(), sent.recv().await.unwrap()]), vec![ATTACHED_1, "1:"]);
        out(&backlog, &lane, "k"); // more could come, but none is queued
        assert_eq!(shown(vec![sent.recv().await.unwrap()]), vec!["1:k"]);
        assert_eq!(tokio::time::Instant::now() - t0, Duration::ZERO, "the lone chunk was held back");
        out(&backlog, &lane, "e");
        assert_eq!(shown(vec![sent.recv().await.unwrap()]), vec!["1:e"], "an idle connection must not merge chunks over time");
        assert_eq!(tokio::time::Instant::now() - t0, Duration::ZERO, "the second chunk was held back");
    }

    #[tokio::test]
    async fn output_queued_behind_a_slow_send_is_merged_and_released() {
        let gate = Arc::new(tokio::sync::Semaphore::new(2)); // `Attached` and the replay
        let (sink, mut sent) = channel_sink(Arc::clone(&gate));
        let backlog = backlog();
        let lane = opened(&backlog, 1);
        tokio::spawn(write_loop(Arc::clone(&backlog), sink));
        out(&backlog, &lane, "first");
        tokio::time::sleep(Duration::from_millis(100)).await; // the writer is now stuck sending it
        for i in 0..100 {
            out(&backlog, &lane, &format!("{i},"));
        }
        assert!(backlog.push(&lane, &Event::Exited(1, Some(0), false)));
        backlog.finish();
        gate.add_permits(1000);
        let mut got = Vec::new();
        while let Some(m) = sent.recv().await {
            got.push(m);
        }
        let want: String = (0..100).map(|i| format!("{i},")).collect();
        assert_eq!(
            shown(got),
            vec![ATTACHED_1.to_string(), "1:".into(), "1:first".into(), format!("1:{want}"), r#"{"type":"exited","session_id":1,"exit_code":0}"#.into()]
        );
        assert_eq!(backlog.queued(), 0, "written bytes were not released");
    }

    /// Everything of an attachment let go of while queued (output, replay, its control messages) is
    /// dropped unsent, at once and even while the socket is blocked; other output still goes out.
    #[tokio::test]
    async fn the_writer_never_sends_what_a_closed_lane_held() {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let (sink, mut sent) = channel_sink(Arc::clone(&gate));
        let backlog = backlog();
        let other = opened(&backlog, 2);
        tokio::spawn(write_loop(Arc::clone(&backlog), sink));
        out(&backlog, &other, "first");
        tokio::time::sleep(Duration::from_millis(100)).await; // the writer is stuck sending its batch
        let old = opened(&backlog, 1);
        out(&backlog, &old, "old-a");
        assert!(backlog.push(&old, &Event::Exited(1, None, false)));
        out(&backlog, &other, "other");
        backlog.close(&old); // overrun (or detached) while queued
        assert_eq!(backlog.queued_for(&old), 0);
        backlog.finish();
        gate.add_permits(1000);
        let mut got = Vec::new();
        while let Some(m) = sent.recv().await {
            got.push(m);
        }
        assert_eq!(shown(got)[2..], ["2:first", "2:other"]);
        assert_eq!(backlog.queued(), 0, "bytes left counted after the writer finished");
    }

    /// A hidden overrun session counts as quiet only after a whole check period of writing little;
    /// right after the overrun even a flood has written almost nothing.
    #[test]
    fn a_session_is_quiet_only_over_a_whole_check_period() {
        let t0 = tokio::time::Instant::now();
        let mut p = Overrun::new(1, 1000, t0);
        p.check(Some(1001), t0 + Duration::from_millis(1));
        assert!(!p.quiet, "judged quiet before a whole period had passed");
        p.check(Some(1000 + 10 * RESYNC_QUIET_BYTES), t0 + RESYNC_CHECK);
        assert!(!p.quiet, "a flood was judged quiet");
        let t1 = t0 + RESYNC_CHECK;
        p.check(Some(1000 + 10 * RESYNC_QUIET_BYTES + RESYNC_QUIET_BYTES), t1 + RESYNC_CHECK);
        assert!(p.quiet, "writing no more than the allowance is quiet");
        let mut gone = Overrun::new(2, 0, t0);
        gone.check(None, t0);
        assert!(gone.quiet, "a session that is gone must be resynced to report its end");
    }

    /// A failed send (the socket is gone) stops the writer, and the backlog queues nothing more.
    #[tokio::test]
    async fn a_failed_send_abandons_the_backlog() {
        let backlog = backlog();
        let lane = opened(&backlog, 1);
        let sink = futures_util::sink::unfold((), |(), _m: Message| async { Err::<(), ()>(()) });
        write_loop(Arc::clone(&backlog), Box::pin(sink)).await;
        assert!(lane.is_stale());
        assert!(!backlog.push(&lane, &Event::Output(1, Chunk::new(1, b"x"))));
        assert_eq!(backlog.queued(), 0);
    }

    #[test]
    fn origins_other_than_the_kaava_webview_are_refused() {
        let req = |origin: Option<&str>| {
            let mut b = Request::builder().uri("/");
            if let Some(o) = origin {
                b = b.header(ORIGIN, o);
            }
            b.body(()).unwrap()
        };
        for ok in [None, Some("http://tauri.localhost"), Some("https://tauri.localhost"), Some("tauri://localhost"), Some("http://localhost:1420")] {
            assert!(check_origin(&req(ok), Response::new(())).is_ok(), "{ok:?}");
        }
        for bad in ["https://evil.example", "http://tauri.localhost.evil.example", "null", "http://localhost:1421", "http://127.0.0.1"] {
            let refused = check_origin(&req(Some(bad)), Response::new(())).expect_err(bad);
            assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{bad}");
        }
    }
}
