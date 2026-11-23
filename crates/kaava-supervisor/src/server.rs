//! The supervisor's WebSocket server: token-authenticated, loopback only.
//!
//! Control messages are JSON text frames ([`ClientMsg`] / [`ServerMsg`]); PTY output goes out as
//! binary frames in the [`kaava_ipc::frame`] format. Each connection has one writer task that owns
//! the socket, so an attachment's `Attached`, its replay frame, `Exited` if the session has ended,
//! and then its live output always arrive in that order. The replay frame is sent even for an
//! empty scrollback (header only), so a client never has to infer which frame is the replay.
//!
//! # Slow clients: bounded output
//!
//! Each connection counts the output bytes queued toward it (live output and replays) until they
//! are written to its socket. Live output may not take that count past
//! [`ServerConfig::max_queued_output`] ([`MAX_QUEUED_OUTPUT`] by default: twice a session's 4 MiB
//! scrollback). A session whose next chunk would pass it is *overrun* on that connection: its live
//! stream there stops, and its output still queued there is dropped unsent. Once less than
//! [`ServerConfig::resync_below`] ([`RESYNC_BELOW`]) is queued, the server re-attaches it exactly as
//! for a client's `attach` (snapshot and subscription taken atomically): `Attached`, the scrollback
//! as one replay frame, `Exited` if the session has ended, then live output again. Overrun
//! sessions are resynced one at a time, each after the previous replay has drained. The PTY reader
//! is never held up, and other connections, including other clients of the same session, are
//! unaffected.
//!
//! **Protocol:** a client can therefore receive an `Attached` it did not ask for, for a session it
//! is already attached to, at any time. It handles it exactly like the reply to its own
//! re-attach: reset that session's terminal, then write the replay that follows.
use std::{
    collections::{HashMap, VecDeque},
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use futures_util::{Sink, SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, ServerMsg, SessionId};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{
        Notify, OwnedSemaphorePermit, Semaphore,
        mpsc::{UnboundedReceiver, UnboundedSender, error::TryRecvError, unbounded_channel},
    },
    task::JoinHandle,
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

use crate::{
    programs,
    session::{Attachment, Backlog, Event, FRAME_HEADER, SessionManager},
};

/// Upper bound for one merged output frame (keeps a single frame from monopolising the socket).
pub const MAX_FRAME_BYTES: usize = 256 * 1024;
/// Most queued items the writer takes in one go before it sends.
const MAX_BATCH: usize = 4096;
/// A client must complete the WebSocket handshake and its `hello` within this time.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Most output bytes queued toward one connection: twice a session's 4 MiB scrollback.
pub const MAX_QUEUED_OUTPUT: usize = 8 << 20;
/// An overrun session is resynced once less than this is queued toward its connection.
pub const RESYNC_BELOW: usize = 1 << 20;
/// Largest message (and frame: clients send messages unfragmented) a client may send; a paste
/// is one `input` message.
pub const MAX_MESSAGE_BYTES: usize = 32 << 20;
/// Most connections that may be between accept and a valid `hello` at once.
pub const MAX_UNAUTHENTICATED: usize = 16;
/// Pause after a failed accept (out of handles, say), so the loop does not spin on it.
const ACCEPT_ERROR_PAUSE: Duration = Duration::from_millis(50);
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
    pub max_unauthenticated: usize,
    /// Test hook: each authenticated connection's output backlog, in the order they authenticated.
    pub backlogs: Option<Arc<Mutex<Vec<Arc<Backlog>>>>>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            hello_timeout: HELLO_TIMEOUT,
            max_queued_output: MAX_QUEUED_OUTPUT,
            resync_below: RESYNC_BELOW,
            max_unauthenticated: MAX_UNAUTHENTICATED,
            backlogs: None,
        }
    }
}

type Stale = Arc<AtomicBool>;

/// What a connection's writer task sends, in order.
#[derive(Debug)]
pub enum Outgoing {
    /// An attachment's live PTY output, shared with the session's other subscribers (no copy until
    /// framing). Counted in the connection's backlog.
    Output { session: SessionId, data: Arc<[u8]>, stale: Stale },
    /// An attachment's replay: a whole output frame. Its payload is counted in the backlog.
    Replay { frame: Vec<u8>, stale: Stale },
    /// A control message that belongs to an attachment (`Attached`, `Exited`).
    Event { msg: ServerMsg, stale: Stale },
    /// Any other control message.
    Msg(ServerMsg),
}

impl Outgoing {
    /// Its attachment went stale (overrun, detached, or replaced): drop it unsent.
    fn is_stale(&self) -> bool {
        match self {
            Outgoing::Output { stale, .. } | Outgoing::Replay { stale, .. } | Outgoing::Event { stale, .. } => stale.load(Ordering::SeqCst),
            Outgoing::Msg(_) => false,
        }
    }

    /// The bytes it holds in the connection's backlog.
    fn queued_bytes(&self) -> usize {
        match self {
            Outgoing::Output { data, .. } => data.len(),
            Outgoing::Replay { frame, .. } => frame.len() - FRAME_HEADER,
            Outgoing::Event { .. } | Outgoing::Msg(_) => 0,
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
    check_loopback(listener.local_addr()?)?;
    let unauthenticated = Arc::new(Semaphore::new(config.max_unauthenticated));
    let shared = Arc::new(Shared { token, manager, shutdown, spawns: Arc::default(), config });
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
    let _ = tokio::time::timeout(SPAWN_DRAIN, shared.spawns.close_and_wait()).await;
    // Blocks for up to the close grace period: not on a runtime worker.
    let m = Arc::clone(&shared.manager);
    tokio::task::spawn_blocking(move || m.kill_all()).await?;
    Ok(())
}

async fn handle_conn(stream: TcpStream, permit: OwnedSemaphorePermit, shared: Arc<Shared>) -> Result<()> {
    let ws_config = WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE_BYTES)).max_frame_size(Some(MAX_MESSAGE_BYTES));
    let hello = async {
        let ws = accept_hdr_async_with_config(stream, check_origin, Some(ws_config)).await?;
        let (sink, mut source) = ws.split();
        // The first frame must be a text `hello` with the exact token; anything else is refused
        // before any other message is looked at.
        let authed = match source.next().await {
            Some(Ok(Message::Text(t))) => {
                matches!(serde_json::from_str::<ClientMsg>(t.as_str()), Ok(ClientMsg::Hello { token: got }) if token_matches(&got, &shared.token))
            }
            _ => false,
        };
        anyhow::Ok((sink, source, authed))
    };
    let Ok(handshake) = tokio::time::timeout(shared.config.hello_timeout, hello).await else {
        return Ok(()); // silent client: drop it
    };
    drop(permit);
    let (mut sink, mut source, authed) = handshake?;
    if !authed {
        let _ = sink.send(text(&ServerMsg::Error { message: "unauthorized".into() })).await;
        let _ = sink.close().await;
        return Ok(());
    }
    sink.send(text(&ServerMsg::Welcome { supervisor_version: env!("CARGO_PKG_VERSION").into() })).await?;

    let backlog = Arc::new(Backlog::new(shared.config.max_queued_output, shared.config.resync_below));
    if let Some(hook) = &shared.config.backlogs {
        hook.lock().unwrap().push(Arc::clone(&backlog));
    }
    // Single writer task: every outgoing frame goes through `out`, which preserves ordering
    // between an attachment's Attached message, its replay frame, and its live output.
    let (out, out_rx) = unbounded_channel::<Outgoing>();
    let writer = tokio::spawn(write_loop(out_rx, sink, Arc::clone(&backlog)));
    let (overrun_tx, mut overrun_rx) = unbounded_channel();
    let mut conn = Conn { shared, out, backlog, overrun_tx, attached: HashMap::new(), resync: VecDeque::new() };

    loop {
        tokio::select! {
            frame = source.next() => {
                let t = match frame {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => continue,
                };
                let result = match serde_json::from_str::<ClientMsg>(t.as_str()) {
                    Ok(m) => conn.handle(m),
                    Err(e) => Err(anyhow!("bad message: {e}")),
                };
                if let Err(e) = result {
                    conn.send(Outgoing::Msg(ServerMsg::Error { message: format!("{e:#}") }));
                }
            }
            Some((id, stale)) = overrun_rx.recv() => conn.overrun(id, &stale),
            () = conn.backlog.below_low_water(), if !conn.resync.is_empty() => conn.resync_next(),
        }
    }

    let ids: Vec<_> = conn.attached.keys().copied().collect();
    for id in ids {
        conn.detach(id);
    }
    drop(conn); // with the forwarders' senders gone too, the writer finishes what is queued
    let _ = writer.await;
    Ok(())
}

/// One connection's attachment to a session.
enum Slot {
    Live { stale: Stale, task: JoinHandle<()> },
    /// Overrun: waiting for the connection's queue to drain before it is re-attached.
    Resync,
}

/// One authenticated connection, run by its reader loop alone (so attach, detach and resync never
/// race each other).
struct Conn {
    shared: Arc<Shared>,
    out: UnboundedSender<Outgoing>,
    backlog: Arc<Backlog>,
    /// Forwarders report an overrun stream here.
    overrun_tx: UnboundedSender<(SessionId, Stale)>,
    attached: HashMap<SessionId, Slot>,
    /// Overrun sessions, in the order they are resynced.
    resync: VecDeque<SessionId>,
}

impl Conn {
    fn send(&self, item: Outgoing) {
        // Fails only once the writer has stopped (the socket is gone); the reader loop ends soon.
        let _ = self.out.send(item);
    }

    fn handle(&mut self, msg: ClientMsg) -> Result<()> {
        let manager = &self.shared.manager;
        match msg {
            ClientMsg::Hello { .. } => bail!("already authenticated"),
            ClientMsg::Spawn { program, cwd, cols, rows } => {
                let Some(guard) = self.shared.spawns.begin() else { bail!("supervisor is stopping") };
                // Building the environment and starting the process block for a while; run them off
                // the runtime and keep reading this client's messages (its keystrokes) meanwhile.
                let (manager, out) = (Arc::clone(manager), self.out.clone());
                tokio::spawn(async move {
                    let spawned = tokio::task::spawn_blocking(move || {
                        let spec = programs::spawn_spec(program, cwd, cols, rows).map_err(|e| anyhow!(e))?;
                        manager.spawn(program, spec)
                    })
                    .await;
                    drop(guard);
                    let reply = match spawned {
                        Ok(Ok(session)) => ServerMsg::Spawned { session },
                        Ok(Err(e)) => ServerMsg::Error { message: format!("{e:#}") },
                        Err(e) => ServerMsg::Error { message: format!("spawn failed: {e}") },
                    };
                    let _ = out.send(Outgoing::Msg(reply));
                });
            }
            ClientMsg::List => self.send(Outgoing::Msg(ServerMsg::Sessions { sessions: manager.list() })),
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
            ClientMsg::Input { session_id, data } => manager.send_input(session_id, data.into_bytes())?,
            ClientMsg::Resize { session_id, cols, rows } => manager.resize(session_id, cols, rows)?,
            ClientMsg::Kill { session_id } => manager.kill(session_id)?,
            ClientMsg::Shutdown => self.shared.shutdown.notify_one(),
        }
        Ok(())
    }

    /// Queues `Attached`, the replay, and `Exited` if the session has ended, then starts the live
    /// stream: snapshot and subscription were taken together, so nothing is lost or repeated.
    fn attach(&mut self, id: SessionId) -> Result<()> {
        let Attachment { info, replay_frame, events, subscriber, stale } = self.shared.manager.attach_bounded(id, &self.backlog)?;
        for item in attachment_start(id, info, replay_frame, &stale) {
            self.send(item);
        }
        let forwarding = Forwarding {
            id,
            events,
            subscriber,
            stale: Arc::clone(&stale),
            manager: Arc::clone(&self.shared.manager),
            backlog: Arc::clone(&self.backlog),
        };
        let task = tokio::spawn(forward(forwarding, self.out.clone(), self.overrun_tx.clone()));
        self.attached.insert(id, Slot::Live { stale, task });
        Ok(())
    }

    /// Stops the session's stream to this connection; what it still has queued is dropped.
    fn detach(&mut self, id: SessionId) {
        if let Some(Slot::Live { stale, task }) = self.attached.remove(&id) {
            stale.store(true, Ordering::SeqCst);
            task.abort(); // its `Forwarding` unsubscribes as it is dropped
        }
    }

    /// A forwarder's stream ended stale. If that is still the session's attachment here, it was
    /// overrun (not detached or replaced meanwhile): resync it once the queue has drained.
    fn overrun(&mut self, id: SessionId, stale: &Stale) {
        if let Some(Slot::Live { stale: current, .. }) = self.attached.get(&id)
            && Arc::ptr_eq(current, stale)
        {
            self.attached.insert(id, Slot::Resync);
            self.resync.push_back(id);
        }
    }

    /// Resyncs the next overrun session; the rest wait until its replay has drained too.
    fn resync_next(&mut self) {
        while let Some(id) = self.resync.pop_front() {
            if !matches!(self.attached.get(&id), Some(Slot::Resync)) {
                continue; // detached or re-attached meanwhile
            }
            if self.attach(id).is_err() {
                // Removed while its stream was cut: it had exited (only an exited session is
                // removed), and that `Exited` was among the output dropped. Report it now.
                self.attached.remove(&id);
                self.send(Outgoing::Msg(ServerMsg::Exited { session_id: id, exit_code: None }));
            }
            return;
        }
    }
}

/// A live subscription being forwarded to a connection. Dropping it (the forwarder ended or was
/// aborted) unsubscribes, and releases what it was handed but never forwarded.
struct Forwarding {
    id: SessionId,
    events: UnboundedReceiver<Event>,
    subscriber: u64,
    stale: Stale,
    manager: Arc<SessionManager>,
    backlog: Arc<Backlog>,
}

impl Drop for Forwarding {
    fn drop(&mut self) {
        self.manager.detach(self.id, self.subscriber);
        self.events.close();
        while let Ok(ev) = self.events.try_recv() {
            if let Event::Output(_, bytes) = ev {
                self.backlog.release(bytes.len());
            }
        }
    }
}

/// Moves one attachment's events to the connection's writer. Ends when the session's stream does
/// (after `Exited`, when the session is removed, or when it is overrun, which it reports to the
/// connection) or the connection goes away.
async fn forward(mut f: Forwarding, out: UnboundedSender<Outgoing>, overrun: UnboundedSender<(SessionId, Stale)>) {
    while let Some(ev) = f.events.recv().await {
        let item = match ev {
            Event::Output(session, data) => {
                if f.stale.load(Ordering::SeqCst) {
                    f.backlog.release(data.len());
                    continue;
                }
                Outgoing::Output { session, data, stale: Arc::clone(&f.stale) }
            }
            Event::Exited(session_id, exit_code) => Outgoing::Event { msg: ServerMsg::Exited { session_id, exit_code }, stale: Arc::clone(&f.stale) },
        };
        if out.send(item).is_err() {
            return;
        }
    }
    if f.stale.load(Ordering::SeqCst) {
        let _ = overrun.send((f.id, Arc::clone(&f.stale)));
    }
}

/// Owns the socket. Sends each item as soon as it arrives; whatever queued up while the previous
/// send was in progress (a slow client, a flood of output) is taken at once and merged into as few
/// frames as possible. An idle connection's lone keystroke echo is never held back. Items of a
/// stale attachment are dropped unsent; every counted byte is released from `backlog` once it has
/// been written (or dropped).
pub async fn write_loop<S>(mut rx: UnboundedReceiver<Outgoing>, mut sink: S, backlog: Arc<Backlog>)
where
    S: Sink<Message> + Unpin,
{
    let mut batch = Vec::new();
    while let Some(first) = rx.recv().await {
        batch.push(first);
        let mut open = true;
        while batch.len() < MAX_BATCH {
            match rx.try_recv() {
                Ok(item) => batch.push(item),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    open = false;
                    break;
                }
            }
        }
        let mut done = 0;
        batch.retain(|item| {
            done += item.queued_bytes();
            !item.is_stale()
        });
        for m in frames(batch.drain(..), MAX_FRAME_BYTES) {
            if sink.feed(m).await.is_err() {
                return;
            }
        }
        let flushed = sink.flush().await.is_ok();
        backlog.release(done);
        if !flushed || !open {
            break;
        }
    }
    let _ = sink.close().await;
}

/// What an attachment starts with: `Attached`, the replay frame, and `Exited` if the session has
/// ended (its own `Exited` went out before this attach, and its stream is already closed). The
/// replay frame is sent even when the scrollback is empty (a header-only frame), so a client
/// always knows which frame is the replay.
fn attachment_start(id: SessionId, info: kaava_ipc::SessionInfo, replay_frame: Vec<u8>, stale: &Stale) -> Vec<Outgoing> {
    let (alive, exit_code) = (info.alive, info.exit_code);
    let mut items = vec![
        Outgoing::Event { msg: ServerMsg::Attached { session: info }, stale: Arc::clone(stale) },
        Outgoing::Replay { frame: replay_frame, stale: Arc::clone(stale) },
    ];
    if !alive {
        items.push(Outgoing::Event { msg: ServerMsg::Exited { session_id: id, exit_code }, stale: Arc::clone(stale) });
    }
    items
}

/// Turns queued items into WebSocket messages, in order. Consecutive output of one session is
/// merged into a single frame of at most `max_bytes` payload; each byte is copied once, into its
/// frame. Output never merges across sessions or across a control message or replay.
pub fn frames(items: impl IntoIterator<Item = Outgoing>, max_bytes: usize) -> Vec<Message> {
    let mut out = Vec::new();
    let mut items = items.into_iter().peekable();
    let mut run: Vec<Arc<[u8]>> = Vec::new();
    while let Some(item) = items.next() {
        match item {
            Outgoing::Output { session: id, data: first, .. } => {
                let mut len = first.len();
                run.push(first);
                while let Some(Outgoing::Output { session: next_id, data: next, .. }) = items.peek() {
                    if *next_id != id || len + next.len() > max_bytes {
                        break;
                    }
                    len += next.len();
                    let Some(Outgoing::Output { data: next, .. }) = items.next() else { unreachable!() };
                    run.push(next);
                }
                let mut frame = Vec::with_capacity(FRAME_HEADER + len);
                frame.extend_from_slice(&id.to_le_bytes());
                for chunk in &run {
                    frame.extend_from_slice(chunk);
                }
                run.clear();
                out.push(Message::Binary(frame.into()));
            }
            Outgoing::Replay { frame, .. } => out.push(Message::Binary(frame.into())),
            Outgoing::Event { msg, .. } | Outgoing::Msg(msg) => out.push(text(&msg)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaava_ipc::{decode_output, encode_output};

    fn live() -> Stale {
        Arc::default()
    }

    fn o(id: u32, s: &str) -> Outgoing {
        Outgoing::Output { session: id, data: Arc::from(s.as_bytes()), stale: live() }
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

    fn exited(id: u32) -> Outgoing {
        Outgoing::Msg(ServerMsg::Exited { session_id: id, exit_code: Some(0) })
    }

    fn backlog() -> Arc<Backlog> {
        Arc::new(Backlog::new(1 << 20, 1 << 10))
    }

    /// Live output counted in `backlog`, as a session hands it to an attachment.
    fn counted(backlog: &Backlog, id: u32, s: &str) -> Outgoing {
        backlog.add(s.len());
        o(id, s)
    }

    fn session(id: u32, alive: bool) -> kaava_ipc::SessionInfo {
        kaava_ipc::SessionInfo { session_id: id, title: format!("S{id:02} · Shell"), program: kaava_ipc::Program::Shell, alive, exit_code: (!alive).then_some(2) }
    }

    /// An empty scrollback still gets its replay frame (header only), so the client never has to
    /// guess whether the next frame is the replay or live output.
    #[test]
    fn an_attachment_starts_with_attached_then_the_replay_even_when_it_is_empty() {
        let got = shown(frames(attachment_start(3, session(3, true), encode_output(3, b""), &live()), 1024));
        assert_eq!(got, vec![r#"{"type":"attached","session":{"session_id":3,"title":"S03 · Shell","program":"shell","alive":true,"exit_code":null}}"#.to_string(), "3:".into()]);
    }

    #[test]
    fn an_attachment_of_an_exited_session_ends_with_its_exit() {
        let got = shown(frames(attachment_start(3, session(3, false), encode_output(3, b"bye"), &live()), 1024));
        assert_eq!(got[1..], ["3:bye".to_string(), r#"{"type":"exited","session_id":3,"exit_code":2}"#.into()]);
    }

    /// The empty replay frame is not merged into the live output after it.
    #[test]
    fn an_empty_replay_frame_stays_its_own_frame() {
        let items = vec![Outgoing::Replay { frame: encode_output(1, b""), stale: live() }, o(1, "live")];
        assert_eq!(shown(frames(items, 1024)), vec!["1:", "1:live"]);
    }

    #[test]
    fn merges_consecutive_output_and_keeps_exit_after_it() {
        let got = shown(frames(vec![o(1, "ab"), o(1, "c"), exited(1), o(1, "z")], 1024));
        assert_eq!(got, vec!["1:abc".to_string(), r#"{"type":"exited","session_id":1,"exit_code":0}"#.into(), "1:z".into()]);
    }

    #[test]
    fn respects_the_frame_size_limit_at_the_boundary() {
        assert_eq!(shown(frames(vec![o(1, "abc"), o(1, "de")], 5)), vec!["1:abcde"]);
        assert_eq!(shown(frames(vec![o(1, "abc"), o(1, "de")], 4)), vec!["1:abc", "1:de"]);
        // A chunk bigger than the limit on its own still goes out whole.
        assert_eq!(shown(frames(vec![o(1, "abcdef"), o(1, "g")], 4)), vec!["1:abcdef", "1:g"]);
    }

    #[test]
    fn never_merges_across_sessions() {
        assert_eq!(shown(frames(vec![o(1, "a"), o(2, "b"), o(1, "c")], 1024)), vec!["1:a", "2:b", "1:c"]);
    }

    #[test]
    fn replay_frames_pass_through_in_order() {
        let replay = Outgoing::Replay { frame: encode_output(1, b"history"), stale: live() };
        assert_eq!(
            shown(frames(vec![replay, o(1, "live")], 1024)),
            vec!["1:history", "1:live"],
            "the replay frame must not swallow or reorder live output"
        );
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

    #[test]
    fn only_loopback_addresses_are_served() {
        assert!(check_loopback("127.0.0.1:1".parse().unwrap()).is_ok());
        assert!(check_loopback("[::1]:1".parse().unwrap()).is_ok());
        assert!(check_loopback("0.0.0.0:1".parse().unwrap()).is_err());
        assert!(check_loopback("192.168.1.5:1".parse().unwrap()).is_err());
        assert!(check_loopback("[::]:1".parse().unwrap()).is_err());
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
        let (tx, rx) = unbounded_channel();
        let backlog = backlog();
        tokio::spawn(write_loop(rx, sink, Arc::clone(&backlog)));
        let t0 = tokio::time::Instant::now();
        tx.send(counted(&backlog, 1, "k")).unwrap(); // the sender stays open: more could come, but none is queued
        assert_eq!(shown(vec![sent.recv().await.unwrap()]), vec!["1:k"]);
        assert_eq!(tokio::time::Instant::now() - t0, Duration::ZERO, "the lone chunk was held back");
        tx.send(counted(&backlog, 1, "e")).unwrap();
        assert_eq!(shown(vec![sent.recv().await.unwrap()]), vec!["1:e"], "an idle connection must not merge chunks over time");
        assert_eq!(tokio::time::Instant::now() - t0, Duration::ZERO, "the second chunk was held back");
    }

    #[tokio::test]
    async fn output_queued_behind_a_slow_send_is_merged_into_one_frame() {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let (sink, mut sent) = channel_sink(Arc::clone(&gate));
        let (tx, rx) = unbounded_channel();
        let backlog = backlog();
        tokio::spawn(write_loop(rx, sink, Arc::clone(&backlog)));
        tx.send(counted(&backlog, 1, "first")).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await; // the writer is now stuck sending it
        for i in 0..100 {
            tx.send(counted(&backlog, 1, &format!("{i},"))).unwrap();
        }
        tx.send(exited(1)).unwrap();
        drop(tx);
        gate.add_permits(1000);
        let mut got = Vec::new();
        while let Some(m) = sent.recv().await {
            got.push(m);
        }
        let want: String = (0..100).map(|i| format!("{i},")).collect();
        assert_eq!(
            shown(got),
            vec!["1:first".to_string(), format!("1:{want}"), r#"{"type":"exited","session_id":1,"exit_code":0}"#.into()]
        );
        assert_eq!(backlog.queued(), 0, "written bytes were not released");
    }

    /// Everything of an attachment that went stale while queued (output, replay, its control
    /// messages) is dropped unsent, other output still goes out, and every counted byte is
    /// released once written or dropped.
    #[tokio::test]
    async fn the_writer_drops_a_stale_attachment_and_releases_its_bytes() {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let (sink, mut sent) = channel_sink(Arc::clone(&gate));
        let backlog = backlog();
        let (tx, rx) = unbounded_channel();
        tokio::spawn(write_loop(rx, sink, Arc::clone(&backlog)));
        let old: Stale = live();
        let item = |session: u32, s: &str, stale: &Stale| {
            backlog.add(s.len());
            Outgoing::Output { session, data: Arc::from(s.as_bytes()), stale: Arc::clone(stale) }
        };
        tx.send(item(2, "first", &live())).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await; // the writer is stuck sending it
        tx.send(item(1, "old-a", &old)).unwrap();
        backlog.add(6);
        tx.send(Outgoing::Replay { frame: encode_output(1, b"replay"), stale: Arc::clone(&old) }).unwrap();
        tx.send(Outgoing::Event { msg: ServerMsg::Exited { session_id: 1, exit_code: None }, stale: Arc::clone(&old) }).unwrap();
        tx.send(item(2, "other", &live())).unwrap();
        old.store(true, Ordering::SeqCst); // overrun (or detached) while queued
        drop(tx);
        gate.add_permits(1000);
        let mut got = Vec::new();
        while let Some(m) = sent.recv().await {
            got.push(m);
        }
        assert_eq!(shown(got), vec!["2:first", "2:other"]);
        assert_eq!(backlog.queued(), 0, "bytes left counted after the writer finished");
    }

    /// Detaching aborts the forwarder with output possibly still in its channel: counted, never
    /// forwarded. Dropping it must release those bytes, or the connection's backlog leaks until
    /// every later chunk overruns.
    #[test]
    fn a_dropped_forwarder_releases_what_it_never_forwarded() {
        let backlog = backlog();
        let (tx, events) = unbounded_channel();
        for s in ["ab", "cde"] {
            backlog.add(s.len());
            tx.send(Event::Output(1, Arc::from(s.as_bytes()))).unwrap();
        }
        tx.send(Event::Exited(1, Some(0))).unwrap();
        let manager = Arc::new(SessionManager::new(16));
        drop(Forwarding { id: 1, events, subscriber: 1, stale: live(), manager, backlog: Arc::clone(&backlog) });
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
