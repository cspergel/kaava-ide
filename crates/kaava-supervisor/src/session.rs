use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use kaava_ipc::{Program, SessionId, SessionInfo};
use tokio::sync::{
    Notify,
    mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
};

use crate::{
    pty::{self, PtyHandles, SpawnSpec},
    scrollback::Scrollback,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Output(SessionId, Arc<[u8]>),
    /// The last event of a session: its subscribers' channels close right after it.
    Exited(SessionId, Option<u32>),
}

/// Bytes of output on their way to one consumer (a client connection) and not yet delivered:
/// the live output its attachments were handed, plus the replays they started with. The consumer
/// [`release`](Self::release)s what it has delivered or dropped.
///
/// A bounded attachment ([`SessionManager::attach_bounded`]) is handed a chunk only if that keeps
/// the backlog within its cap. Otherwise the attachment is *overrun*: its stream ends there and
/// it is marked stale (see [`Attachment::stale`]). A session never waits on a backlog.
pub struct Backlog {
    queued: AtomicUsize,
    peak: AtomicUsize,
    overruns: AtomicUsize,
    cap: usize,
    low_water: usize,
    drained: Notify,
}

impl Backlog {
    pub fn new(cap: usize, low_water: usize) -> Self {
        Self {
            queued: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            overruns: AtomicUsize::new(0),
            cap,
            low_water,
            drained: Notify::new(),
        }
    }

    pub fn queued(&self) -> usize {
        self.queued.load(Ordering::SeqCst)
    }

    /// The most that was ever queued at once.
    pub fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }

    /// How many times an attachment has been overrun.
    pub fn overruns(&self) -> usize {
        self.overruns.load(Ordering::SeqCst)
    }

    /// Adds `n` if that keeps the backlog within its cap.
    pub(crate) fn try_add(&self, n: usize) -> bool {
        match self.queued.try_update(Ordering::SeqCst, Ordering::SeqCst, |q| (q + n <= self.cap).then_some(q + n)) {
            Ok(before) => {
                self.peak.fetch_max(before + n, Ordering::SeqCst);
                true
            }
            Err(_) => {
                self.overruns.fetch_add(1, Ordering::SeqCst);
                false
            }
        }
    }

    /// Adds `n` whatever the cap (a replay: the consumer asked for it, or is being resynced).
    pub(crate) fn add(&self, n: usize) {
        let now = self.queued.fetch_add(n, Ordering::SeqCst) + n;
        self.peak.fetch_max(now, Ordering::SeqCst);
    }

    /// `n` bytes have been delivered, or dropped: they are no longer queued.
    pub fn release(&self, n: usize) {
        if n == 0 {
            return;
        }
        let before = self.queued.fetch_sub(n, Ordering::SeqCst);
        debug_assert!(before >= n, "released {n} of {before} queued bytes");
        if before >= self.low_water && before - n < self.low_water {
            self.drained.notify_waiters();
        }
    }

    /// Returns once less than the low-water mark is queued.
    pub async fn below_low_water(&self) {
        loop {
            let drained = self.drained.notified();
            tokio::pin!(drained);
            // Registered before the check, so a release in between still wakes this.
            drained.as_mut().enable();
            if self.queued() < self.low_water {
                return;
            }
            drained.await;
        }
    }
}

/// Bytes of an output frame before its payload: the session id.
pub const FRAME_HEADER: usize = size_of::<SessionId>();

pub struct Attachment {
    pub info: SessionInfo,
    /// The history as a ready-to-send output frame (the [`kaava_ipc::encode_output`] layout: the
    /// session id, then the bytes), built in place so the history is copied once. See
    /// [`Self::snapshot`].
    pub replay_frame: Vec<u8>,
    /// Live events after the snapshot. Ends (`recv()` returns `None`) after `Exited`; for a session
    /// that had already exited when attached (`info.alive == false`), it ends at once. A bounded
    /// attachment's stream also ends, without `Exited`, when it is overrun.
    pub events: UnboundedReceiver<Event>,
    pub subscriber: u64,
    /// Set when the attachment is overrun (and by its consumer when it lets go of it): whatever
    /// of its output is still queued is stale and is dropped rather than delivered.
    pub stale: Arc<AtomicBool>,
}

impl Attachment {
    /// The history replayed on attach: the scrollback as it was when the live stream began.
    pub fn snapshot(&self) -> &[u8] {
        &self.replay_frame[FRAME_HEADER..]
    }
}

struct Subscriber {
    tx: UnboundedSender<Event>,
    /// `Some` for a bounded attachment.
    backlog: Option<Arc<Backlog>>,
    stale: Arc<AtomicBool>,
}

/// Where a session's process stands.
enum Pty {
    /// `pty::spawn` has not returned yet; a kill requested meanwhile is carried out once it does.
    Starting { kill_requested: bool },
    Running(Arc<PtyHandles>),
    /// Exited; the handles are released.
    Released,
}

struct Session {
    info: SessionInfo,
    scrollback: Scrollback,
    subscribers: HashMap<u64, Subscriber>,
    pty: Pty,
    /// Feeds the session's writer thread (see [`SessionManager::send_input`]); `Some` only while
    /// the session is running.
    input: Option<mpsc::Sender<Vec<u8>>>,
}

impl Session {
    fn new(info: SessionInfo, scrollback_cap: usize) -> Self {
        Self {
            info,
            scrollback: Scrollback::new(scrollback_cap),
            subscribers: HashMap::new(),
            pty: Pty::Starting { kill_requested: false },
            input: None,
        }
    }

    fn is_starting(&self) -> bool {
        matches!(self.pty, Pty::Starting { .. })
    }

    /// Never blocks: an attachment that cannot take more output is dropped instead (overrun).
    fn broadcast(&mut self, ev: Event) {
        let len = match &ev {
            Event::Output(_, bytes) => bytes.len(),
            Event::Exited(..) => 0,
        };
        self.subscribers.retain(|_, sub| {
            if let Some(backlog) = &sub.backlog
                && len > 0
                && !backlog.try_add(len)
            {
                // Its stream ends here (the sender is dropped), and what it has queued is stale.
                sub.stale.store(true, Ordering::SeqCst);
                return false;
            }
            if sub.tx.send(ev.clone()).is_ok() {
                return true;
            }
            if let Some(backlog) = &sub.backlog {
                backlog.release(len);
            }
            false
        });
    }
}

type Sessions = Arc<Mutex<HashMap<SessionId, Session>>>;

/// The reader thread's output callback.
fn record_output(sessions: &Sessions, id: SessionId, bytes: &[u8]) {
    if let Some(s) = sessions.lock().unwrap().get_mut(&id)
        // If the waiter's drain wait timed out, the reader can still deliver bytes after `Exited`;
        // nothing may follow `Exited`, in the stream or in the scrollback a reattach replays.
        && s.info.alive
    {
        s.scrollback.push(bytes);
        s.broadcast(Event::Output(id, Arc::from(bytes)));
    }
}

/// The waiter thread's exit callback (runs once, after the output has drained).
fn record_exit(sessions: &Sessions, id: SessionId, code: Option<u32>) {
    let released = {
        let mut map = sessions.lock().unwrap();
        map.get_mut(&id).map(|s| {
            s.info.alive = false;
            s.info.exit_code = code;
            s.broadcast(Event::Exited(id, code));
            // Dropping the senders ends every subscriber's channel: `Exited` is the last event.
            s.subscribers.clear();
            // Ends the writer thread once it has finished (or failed) what is already queued.
            s.input = None;
            std::mem::replace(&mut s.pty, Pty::Released)
        })
    };
    // See `PtyHandles`: never drop the handles with `sessions` held.
    drop(released);
}

/// Starts the thread that writes a session's queued input, in order. It ends when the session's
/// sender is dropped (at exit, or with the manager), after what is already queued. `None` if no
/// thread could be started; the session then refuses input rather than blocking a caller.
fn start_writer(id: SessionId, handles: Arc<PtyHandles>) -> Option<mpsc::Sender<Vec<u8>>> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let spawned = std::thread::Builder::new().name(format!("pty-writer-{id}")).spawn(move || {
        for data in rx {
            // A failed write means the console is closing; `Exited` reports the outcome, and the
            // rest of the queue fails just as fast.
            let _ = handles.write(&data);
        }
        // `handles` is dropped here, with no lock held (see `PtyHandles`).
    });
    spawned.ok().map(|_| tx)
}

/// How long [`SessionManager::kill_all`] waits for sessions that are still starting to have a
/// process it can end.
pub const STARTING_WAIT: Duration = Duration::from_secs(2);

pub struct SessionManager {
    sessions: Sessions,
    /// Signalled (with `sessions`) whenever a session stops starting: it runs, or is removed.
    started: Condvar,
    /// Set by `kill_all` under the `sessions` lock; no session is added after that.
    stopping: AtomicBool,
    next_id: AtomicU32,
    next_subscriber: AtomicU64,
    scrollback_cap: usize,
}

impl SessionManager {
    pub fn new(scrollback_cap: usize) -> Self {
        Self {
            sessions: Arc::default(),
            started: Condvar::new(),
            stopping: AtomicBool::new(false),
            next_id: AtomicU32::new(1),
            next_subscriber: AtomicU64::new(1),
            scrollback_cap,
        }
    }

    /// Refused ("supervisor is stopping") once [`Self::kill_all`] has started.
    pub fn spawn(&self, program: Program, spec: SpawnSpec) -> Result<SessionInfo> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let label = match program {
            Program::Claude => "Claude Code",
            Program::Shell => "Shell",
        };
        let info = SessionInfo { session_id: id, title: format!("S{id:02} · {label}"), program, alive: true, exit_code: None };
        {
            let mut map = self.sessions.lock().unwrap();
            // Checked under the lock `kill_all` sets it with, so `kill_all` sees every session
            // added here.
            if self.stopping.load(Ordering::SeqCst) {
                bail!("supervisor is stopping");
            }
            // Registered before the PTY starts so the very first output byte has somewhere to go.
            map.insert(id, Session::new(info.clone(), self.scrollback_cap));
        }

        let on_output = {
            let sessions = Arc::clone(&self.sessions);
            move |bytes: &[u8]| record_output(&sessions, id, bytes)
        };
        let on_exit = {
            let sessions = Arc::clone(&self.sessions);
            move |code: Option<u32>| record_exit(&sessions, id, code)
        };

        match pty::spawn(&spec, on_output, on_exit) {
            Ok(handles) => {
                let handles = Arc::new(handles);
                let input = start_writer(id, Arc::clone(&handles));
                let kill_requested = {
                    let mut map = self.sessions.lock().unwrap();
                    let kill = match map.get_mut(&id) {
                        Some(s) => match s.pty {
                            Pty::Starting { kill_requested } => {
                                s.pty = Pty::Running(Arc::clone(&handles));
                                s.input = input;
                                // A waiting `kill_all` ends it with the rest; this covers one
                                // that gave up waiting.
                                kill_requested || self.stopping.load(Ordering::SeqCst)
                            }
                            // Already exited (`record_exit` ran first): nothing to store or kill.
                            Pty::Running(_) | Pty::Released => false,
                        },
                        None => false,
                    };
                    self.started.notify_all();
                    kill
                };
                if kill_requested {
                    // The session exists and is being ended either way, so this is still a
                    // successful spawn.
                    let _ = handles.kill();
                }
                Ok(info)
            }
            Err(e) => {
                self.sessions.lock().unwrap().remove(&id);
                self.started.notify_all();
                Err(e)
            }
        }
    }

    /// Snapshot and subscription are taken under one lock: nothing lost, nothing duplicated.
    /// A session that is still starting cannot be attached to: it may yet fail to start, and is
    /// then removed without an `Exited`.
    pub fn attach(&self, id: SessionId) -> Result<Attachment> {
        self.attach_with(id, None)
    }

    /// As [`Self::attach`], with the attachment's output counted in `backlog`: the replay is
    /// added to it, and the live stream is overrun rather than take it past its cap.
    pub fn attach_bounded(&self, id: SessionId, backlog: &Arc<Backlog>) -> Result<Attachment> {
        self.attach_with(id, Some(backlog))
    }

    fn attach_with(&self, id: SessionId, backlog: Option<&Arc<Backlog>>) -> Result<Attachment> {
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        if s.is_starting() {
            bail!("session {id} is still starting");
        }
        let (tx, rx) = unbounded_channel();
        let subscriber = self.next_subscriber.fetch_add(1, Ordering::SeqCst);
        let stale = Arc::new(AtomicBool::new(false));
        let mut replay_frame = Vec::with_capacity(FRAME_HEADER + s.scrollback.len());
        replay_frame.extend_from_slice(&id.to_le_bytes());
        s.scrollback.append_to(&mut replay_frame);
        if let Some(backlog) = backlog {
            backlog.add(replay_frame.len() - FRAME_HEADER);
        }
        // An exited session sends nothing more, so its subscriber's channel ends straight away.
        if s.info.alive {
            s.subscribers.insert(subscriber, Subscriber { tx, backlog: backlog.cloned(), stale: Arc::clone(&stale) });
        }
        Ok(Attachment { info: s.info.clone(), replay_frame, events: rx, subscriber, stale })
    }

    pub fn detach(&self, id: SessionId, subscriber: u64) {
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
            s.subscribers.remove(&subscriber);
        }
    }

    /// Whether `id` is a session whose program has not exited (false for an unknown session).
    pub fn is_alive(&self, id: SessionId) -> bool {
        self.sessions.lock().unwrap().get(&id).is_some_and(|s| s.info.alive)
    }

    fn handles(&self, id: SessionId) -> Result<Arc<PtyHandles>> {
        let map = self.sessions.lock().unwrap();
        let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        match &s.pty {
            Pty::Running(h) => Ok(Arc::clone(h)),
            Pty::Starting { .. } => Err(anyhow!("session {id} is still starting")),
            Pty::Released => Err(anyhow!("session {id} has exited")),
        }
    }

    /// Writes to the session's console and returns when ConPTY has taken all of `data`, which for
    /// a large write can be seconds (it takes input at about 1 MB/s). Async callers use
    /// [`Self::send_input`].
    pub fn write(&self, id: SessionId, data: &[u8]) -> Result<()> {
        self.handles(id)?.write(data)
    }

    /// Queues `data` for the session's writer thread and returns at once. Input is written in the
    /// order it was queued, and an idle writer starts on it immediately (nothing is batched or
    /// delayed). Errors are those known up front (no such session, still starting, exited); a
    /// write that fails later means the console is gone, and `Exited` follows.
    pub fn send_input(&self, id: SessionId, data: Vec<u8>) -> Result<()> {
        let map = self.sessions.lock().unwrap();
        let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        match (&s.pty, &s.input) {
            (Pty::Running(_), Some(input)) => input.send(data).map_err(|_| anyhow!("session {id} is not accepting input")),
            (Pty::Running(_), None) => Err(anyhow!("session {id} is not accepting input")),
            (Pty::Starting { .. }, _) => Err(anyhow!("session {id} is still starting")),
            (Pty::Released, _) => Err(anyhow!("session {id} has exited")),
        }
    }

    pub fn resize(&self, id: SessionId, cols: u16, rows: u16) -> Result<()> {
        self.handles(id)?.resize(cols, rows)
    }

    /// Ends a live session as closing a Windows Terminal tab does, and returns at once (see
    /// [`PtyHandles::kill`]); `Exited` follows when it is over. Removes an exited session.
    pub fn kill(&self, id: SessionId) -> Result<()> {
        let handles = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            match &mut s.pty {
                Pty::Starting { kill_requested } => {
                    *kill_requested = true; // `spawn` kills it as soon as the handles exist
                    return Ok(());
                }
                Pty::Running(h) => Arc::clone(h),
                Pty::Released => {
                    map.remove(&id);
                    return Ok(());
                }
            }
        };
        handles.kill()
    }

    /// Ends every session at once (supervisor stop), and refuses new ones from then on. A session
    /// still starting is waited for (up to [`STARTING_WAIT`]) and ended with the rest. Blocks for
    /// at most about that plus [`pty::CLOSE_GRACE`], however many sessions there are (see
    /// [`pty::kill_all`]), and returns once the processes it ended are gone.
    pub fn kill_all(&self) {
        let running: Vec<Arc<PtyHandles>> = {
            let map = self.sessions.lock().unwrap();
            self.stopping.store(true, Ordering::SeqCst);
            let (mut map, _) =
                self.started.wait_timeout_while(map, STARTING_WAIT, |map| map.values().any(Session::is_starting)).unwrap();
            map.values_mut()
                .filter_map(|s| match &mut s.pty {
                    // Gave up waiting: `spawn` ends it once it has started.
                    Pty::Starting { kill_requested } => {
                        *kill_requested = true;
                        None
                    }
                    Pty::Running(h) => Some(Arc::clone(h)),
                    Pty::Released => None,
                })
                .collect()
        };
        pty::kill_all(&running.iter().map(|h| &**h).collect::<Vec<_>>());
    }

    /// How many attachments currently receive the session's live output (0 for an unknown or
    /// exited session). Lets tests wait until the server has handled a client's disconnect.
    pub fn subscriber_count(&self, id: SessionId) -> usize {
        self.sessions.lock().unwrap().get(&id).map_or(0, |s| s.subscribers.len())
    }

    /// Every session except those still starting (see [`Self::attach`]).
    pub fn list(&self) -> Vec<SessionInfo> {
        let mut v: Vec<_> = self.sessions.lock().unwrap().values().filter(|s| !s.is_starting()).map(|s| s.info.clone()).collect();
        v.sort_by_key(|s| s.session_id);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::error::TryRecvError;

    fn info(id: SessionId) -> SessionInfo {
        SessionInfo { session_id: id, title: format!("S{id:02}"), program: Program::Shell, alive: true, exit_code: None }
    }

    fn live_session_without_process(id: SessionId, subscribers: impl IntoIterator<Item = (u64, Subscriber)>) -> Sessions {
        let sessions: Sessions = Arc::default();
        let mut s = Session::new(info(id), 1024);
        s.pty = Pty::Released; // no process: only `alive` matters to these tests
        s.subscribers.extend(subscribers);
        sessions.lock().unwrap().insert(id, s);
        sessions
    }

    /// The drain wait after exit is bounded, so the reader can deliver bytes after `Exited`. They
    /// must reach neither subscribers nor the scrollback that a reattach replays.
    #[test]
    fn output_delivered_after_exit_is_dropped() {
        let (tx, mut rx) = unbounded_channel();
        let sessions = live_session_without_process(1, [(1, Subscriber { tx, backlog: None, stale: Arc::default() })]);

        record_output(&sessions, 1, b"before");
        record_exit(&sessions, 1, Some(0));
        record_output(&sessions, 1, b"late");

        assert_eq!(sessions.lock().unwrap()[&1].scrollback.snapshot(), b"before");
        assert_eq!(rx.try_recv().unwrap(), Event::Output(1, Arc::from(&b"before"[..])));
        assert_eq!(rx.try_recv().unwrap(), Event::Exited(1, Some(0)));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    /// A chunk that would take a bounded attachment's backlog past its cap ends that attachment's
    /// stream and marks it stale; nothing is added for it, and an unbounded attachment of the same
    /// session carries on. The PTY reader is never held up.
    #[test]
    fn an_attachment_whose_backlog_is_full_is_overrun_not_waited_for() {
        let backlog = Arc::new(Backlog::new(10, 4));
        let (bounded_tx, mut bounded) = unbounded_channel();
        let (free_tx, mut free) = unbounded_channel();
        let stale = Arc::new(AtomicBool::new(false));
        let sessions = live_session_without_process(
            1,
            [
                (1, Subscriber { tx: bounded_tx, backlog: Some(Arc::clone(&backlog)), stale: Arc::clone(&stale) }),
                (2, Subscriber { tx: free_tx, backlog: None, stale: Arc::default() }),
            ],
        );

        record_output(&sessions, 1, b"123456");
        record_output(&sessions, 1, b"7890"); // exactly at the cap: still fits
        assert!(!stale.load(Ordering::SeqCst));
        record_output(&sessions, 1, b"x"); // one over
        record_output(&sessions, 1, b"y");

        assert!(stale.load(Ordering::SeqCst), "not marked stale");
        assert_eq!((backlog.queued(), backlog.peak(), backlog.overruns()), (10, 10, 1));
        assert_eq!(bounded.try_recv().unwrap(), Event::Output(1, Arc::from(&b"123456"[..])));
        assert_eq!(bounded.try_recv().unwrap(), Event::Output(1, Arc::from(&b"7890"[..])));
        assert_eq!(bounded.try_recv(), Err(TryRecvError::Disconnected), "an overrun stream must end");
        let got: Vec<_> = std::iter::from_fn(|| free.try_recv().ok()).collect();
        assert_eq!(got.len(), 4, "the unbounded attachment lost output: {got:?}");
        assert_eq!(sessions.lock().unwrap()[&1].subscribers.len(), 1);
    }

    #[test]
    fn released_bytes_leave_the_backlog_and_wake_a_waiter_below_low_water() {
        let backlog = Arc::new(Backlog::new(100, 10));
        assert!(backlog.try_add(60));
        backlog.add(200); // a replay may exceed the cap
        assert_eq!((backlog.queued(), backlog.peak()), (260, 260));
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(async {
            let waiter = tokio::spawn({
                let backlog = Arc::clone(&backlog);
                async move { backlog.below_low_water().await }
            });
            tokio::task::yield_now().await;
            backlog.release(251); // 9 left: below the mark
            tokio::time::timeout(Duration::from_secs(5), waiter).await.expect("waiter not woken").unwrap();
        });
        assert_eq!(backlog.queued(), 9);
        assert!(!backlog.try_add(92) && backlog.try_add(91));
    }

    /// A session whose process has not started yet may still fail to start, and is then removed
    /// without an `Exited`. A client that saw it in `list` and attached would keep a tab for it
    /// forever, so it is neither listed nor attachable until `spawn` has returned.
    #[test]
    fn a_session_still_starting_is_neither_listed_nor_attachable() {
        let m = SessionManager::new(1024);
        {
            let mut map = m.sessions.lock().unwrap();
            map.insert(1, Session::new(info(1), 1024)); // Starting
            let mut exited = Session::new(SessionInfo { alive: false, exit_code: Some(0), ..info(2) }, 1024);
            exited.pty = Pty::Released;
            map.insert(2, exited);
        }
        assert_eq!(m.list().iter().map(|s| s.session_id).collect::<Vec<_>>(), vec![2]);
        let err = m.attach(1).err().expect("attached to a session that is still starting").to_string();
        assert!(err.contains("still starting"), "{err}");
        assert!(m.attach(2).is_ok());
    }

    /// The replay frame is the output-frame encoding of the snapshot (one copy, header in place).
    #[test]
    fn the_replay_frame_is_the_encoded_snapshot() {
        let m = SessionManager::new(4);
        let mut s = Session::new(info(7), 4);
        s.pty = Pty::Released;
        s.scrollback.push(b"abcdef"); // wraps: kept "cdef"
        m.sessions.lock().unwrap().insert(7, s);
        let backlog = Arc::new(Backlog::new(1, 1));
        let a = m.attach_bounded(7, &backlog).unwrap();
        assert_eq!(a.replay_frame, kaava_ipc::encode_output(7, b"cdef"));
        assert_eq!(a.snapshot(), b"cdef");
        assert_eq!(backlog.queued(), 4, "the replay counts toward the backlog");
    }
}
