//! Sessions, their scrollback, and the path their output takes to subscribers.
//!
//! # Output: adaptive coalescing
//!
//! ConPTY hands the reader about one line per read, so a flood arrives as tens of thousands of
//! small chunks a second. Each session merges its own output before it is recorded and broadcast
//! ([`Coalescer`]): a chunk that arrives within [`COALESCE_WINDOW`] of the session's previous one is
//! held, with what follows it, until the window since the first held chunk has passed or
//! [`COALESCE_MAX`] bytes are held, whichever comes first. A chunk after a quiet period (the usual
//! keystroke echo) is broadcast at once, with no timer involved. Held output is sent by the
//! manager's timer thread ([`Timers`]: a high-resolution sleep, since tokio's timers on Windows
//! tick at about 15.6 ms), or by the reader itself when the size cap is reached. The reader never
//! waits for either, nor for any subscriber.
//!
//! Merging here, before the broadcast, rather than in each connection's writer: the per-chunk work
//! (the `sessions` lock, the scrollback push, the shared allocation, a channel send and task wake
//! per subscriber, the backlog accounting) is paid once per batch instead of once per read, for
//! every subscriber at once, and the session's own arrival rhythm decides what is back to back
//! (a writer sees every session's output interleaved).
//!
//! # What the supervisor reads in the output
//!
//! Each delivered batch is also scanned ([`crate::vt`]) for the session's kitty keyboard flags and
//! for terminal queries, at delivery, so that both follow exactly what the scrollback holds:
//!
//! - **Kitty flags.** A change is sent to subscribers as [`Event::Kitty`] in the stream, right
//!   after the output that made it (the batch is split there), so a client knows the flags in
//!   effect at every byte; an attachment starts with the flags as of the end of its replay
//!   ([`Attachment::kitty_flags`]).
//! - **Queries** (DA1, kitty's `CSI ? u`, DECRQM). Under the bundled OpenConsole the console host
//!   no longer answers them, and an app that waits for an answer stalls (Claude Code waits 2 s for
//!   DA1 at startup) unless the terminal does. Exactly one reply each: a query in output that
//!   reaches a live subscriber is answered by that client's terminal; one that reaches none (no
//!   client attached, or only overrun ones) is answered by the supervisor, at once, with the reply
//!   in [`crate::vt::reply`]. Delivery and attach both run under the `sessions` lock, so every
//!   batch is either in the replay a client attaches with (whose queries clients never answer) or
//!   in its live stream, never both. A *paused* attachment ([`SessionManager::pause`]: a hidden
//!   tab) is no live client: output that reaches only paused (or overrun) attachments is answered
//!   by the supervisor. Output queued toward a client but dropped before it was written (the
//!   attachment was paused, detached or overrun, or the connection dropped) carries its replies
//!   ([`Chunk::replies`]) and is answered by the supervisor when it is dropped ([`Lane`]): only
//!   what was written to the socket is the client's. What a client receives but never parses (its
//!   connection drops with the output in flight) goes unanswered: the app's own timeout applies,
//!   as with a terminal closed mid-query. The cursor position (CPR) cannot be answered without the
//!   screen, so a detached session's CPR waits for a client (Phase 1: headless VT state). With
//!   several clients attached, each answers.
//!
//! # Stream offsets, and pausing
//!
//! Every delivered byte has an offset in the session's stream ([`Chunk::end`]). A connection's
//! backlog knows how far it has written each attachment ([`Backlog::close`]), so when a paused
//! attachment is resumed ([`SessionManager::resume`]) and the scrollback still holds everything
//! since, only that is sent (a catch-up); otherwise the whole scrollback is replayed.
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    ops::Deref,
    sync::{
        Arc, Condvar, Mutex, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};
use bytes::Bytes;
use kaava_ipc::{Program, SessionId, SessionInfo};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

pub use crate::backlog::{Backlog, Lane};
use crate::{
    pty::{self, PtyHandles, SpawnSpec},
    scrollback::Scrollback,
    vt::{self, KittyFlags, Scanner, VtEvent},
};

/// Most reply bytes kept for a session whose writer does not exist yet (a few queries' worth).
const OWED_MAX: usize = 4096;

/// Output that arrives within this long of the session's previous chunk is held and merged with
/// what follows, and a held batch is sent at most this long after its first chunk arrived.
pub const COALESCE_WINDOW: Duration = Duration::from_millis(1);
/// A held batch is sent as soon as it holds this many bytes.
pub const COALESCE_MAX: usize = 64 * 1024;
/// What a held batch starts with room for (it grows if a batch is bigger), so that a flood's
/// batches seldom reallocate as they grow. A batch is sent in an allocation of at most about twice
/// its size (see [`Coalescer::take`]): a queued batch costs about what a connection counts for it.
const HELD_START: usize = 8 * 1024;

/// One piece of a session's output, kept as a ready-to-send output frame (the
/// [`kaava_ipc::encode_output`] layout: the session id, then the bytes) and shared by every
/// subscriber without a copy. Derefs to the output bytes. Two chunks are equal when their frames
/// are (the same session and bytes), wherever in the stream they are.
#[derive(Clone)]
pub struct Chunk {
    frame: Bytes,
    /// The stream offset just past its last byte; 0 until it is delivered.
    end: u64,
    /// The supervisor's replies to the queries in it: owed by whoever drops it unwritten.
    replies: Bytes,
}

impl Chunk {
    /// Copies `bytes` once, into a frame.
    pub fn new(id: SessionId, bytes: &[u8]) -> Self {
        let mut frame = Vec::with_capacity(FRAME_HEADER + bytes.len());
        frame.extend_from_slice(&id.to_le_bytes());
        frame.extend_from_slice(bytes);
        Self::from_frame(Bytes::from(frame))
    }

    fn from_frame(frame: Bytes) -> Self {
        Self { frame, end: 0, replies: Bytes::new() }
    }

    /// The whole frame, header included (a reference count, not a copy).
    pub fn frame(&self) -> Bytes {
        self.frame.clone()
    }

    /// The stream offset just past its last byte: every byte the session delivered up to and
    /// including this chunk's.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// What the supervisor would answer the queries in it with. A client that is written the
    /// chunk answers them itself; one it is dropped for before being written does not, so whoever
    /// drops it sends these to the program instead ([`Lane`]).
    pub fn replies(&self) -> &[u8] {
        &self.replies
    }

    /// The bytes its allocation holds (it must be the only handle to it).
    #[cfg(test)]
    pub(crate) fn into_capacity(self) -> usize {
        self.frame.try_into_mut().expect("the chunk is shared").capacity()
    }
}

impl PartialEq for Chunk {
    fn eq(&self, other: &Self) -> bool {
        self.frame == other.frame
    }
}

impl Eq for Chunk {}

impl Deref for Chunk {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.frame[FRAME_HEADER..]
    }
}

impl std::fmt::Debug for Chunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Chunk({:?})", String::from_utf8_lossy(self))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Output(SessionId, Chunk),
    /// The session's kitty keyboard flags are now these, as of the end of the `Output` before.
    Kitty(SessionId, u8),
    /// The last event of a session: its subscribers' channels close right after it.
    Exited(SessionId, Option<u32>),
}

/// What [`Coalescer::push`] decided about a chunk.
#[derive(Debug, PartialEq)]
enum Push {
    /// Broadcast this now: the chunk itself, or the held batch it completed.
    Send(Chunk),
    /// Held. `Some(due)`: it started a batch, which must be sent at `due` unless something sends
    /// it first.
    Hold(Option<Instant>),
}

/// One session's output merger (see the module docs). Pure: every decision is given the time it
/// is made at, so tests drive it with a clock of their own.
struct Coalescer {
    window: Duration,
    max: usize,
    /// The batch being built, as a frame (header, then bytes); empty when nothing is held.
    held: Vec<u8>,
    /// When the previous chunk arrived.
    last: Option<Instant>,
    /// When the held batch must go out.
    due: Option<Instant>,
}

impl Coalescer {
    fn new(window: Duration, max: usize) -> Self {
        Self { window, max, held: Vec::new(), last: None, due: None }
    }

    fn push(&mut self, id: SessionId, now: Instant, bytes: &[u8]) -> Push {
        let back_to_back = self.last.is_some_and(|t| now.saturating_duration_since(t) < self.window);
        self.last = Some(now);
        if self.held.is_empty() && !back_to_back {
            // After a quiet period: out at once, no timer.
            return Push::Send(Chunk::new(id, bytes));
        }
        if self.held.is_empty() {
            self.held.reserve(FRAME_HEADER + bytes.len().max(HELD_START));
            self.held.extend_from_slice(&id.to_le_bytes());
        }
        self.held.extend_from_slice(bytes);
        if self.held.len() - FRAME_HEADER >= self.max || self.due.is_some_and(|d| now >= d) {
            return Push::Send(self.take().expect("a batch is held"));
        }
        if self.due.is_some() {
            return Push::Hold(None);
        }
        let due = now + self.window;
        self.due = Some(due);
        Push::Hold(Some(due))
    }

    /// The held batch, if it is due at `now`.
    fn due(&mut self, now: Instant) -> Option<Chunk> {
        if self.due.is_some_and(|d| now >= d) { self.take() } else { None }
    }

    /// The held batch, due or not. `Bytes::from(Vec)` keeps the whole allocation, which stays in
    /// memory as long as the batch is queued anywhere, while a connection's cap counts only its
    /// bytes: a batch that fills less than half of it is moved into one of its own size first.
    /// That is a copy only of batches smaller than [`HELD_START`] / 2 (a status redraw, not a
    /// flood: once grown past its start, a `Vec` is always at least half full), and none for a
    /// chunk sent on its own, which is allocated at its size.
    fn take(&mut self) -> Option<Chunk> {
        self.due = None;
        if self.held.is_empty() {
            return None;
        }
        let mut held = std::mem::take(&mut self.held);
        if held.len() < held.capacity() / 2 {
            held.shrink_to_fit();
        }
        Some(Chunk::from_frame(Bytes::from(held)))
    }
}

/// When held output is due, for every session of a manager; one thread, started on first use.
/// It sleeps with `std::thread::sleep`, which on Windows is a high-resolution waitable timer,
/// where a tokio timer or a condvar timeout waits for the next 15.6 ms system tick.
struct Timers {
    state: Mutex<TimerState>,
    wake: Condvar,
    /// Tests: no thread; they fire due batches themselves ([`fire_due`]).
    manual: bool,
}

#[derive(Default)]
struct TimerState {
    due: BinaryHeap<Reverse<(Instant, SessionId)>>,
    started: bool,
    stop: bool,
}

impl Timers {
    fn new(manual: bool) -> Self {
        Self { state: Mutex::default(), wake: Condvar::new(), manual }
    }

    /// Called with `sessions` locked. False if no timer thread could be started: send it now.
    fn arm(self: &Arc<Self>, sessions: &Sessions, at: Instant, id: SessionId) -> bool {
        let mut st = self.state.lock().unwrap();
        if !st.started && !self.manual {
            let (timers, sessions) = (Arc::clone(self), Arc::downgrade(sessions));
            if std::thread::Builder::new().name("pty-coalesce".into()).spawn(move || timers.run(&sessions)).is_err() {
                return false;
            }
            st.started = true;
        }
        st.due.push(Reverse((at, id)));
        drop(st);
        self.wake.notify_one();
        true
    }

    fn run(&self, sessions: &Weak<Mutex<HashMap<SessionId, Session>>>) {
        loop {
            let next = {
                let mut st = self.state.lock().unwrap();
                loop {
                    if st.stop {
                        return;
                    }
                    if let Some(Reverse((at, _))) = st.due.peek() {
                        break *at;
                    }
                    st = self.wake.wait(st).unwrap();
                }
            };
            let now = Instant::now();
            if next > now {
                // Every deadline is an arrival plus the same window, and arrivals are read under
                // the `sessions` lock that arming is done under, so none armed meanwhile is
                // earlier than this one.
                std::thread::sleep(next - now);
                continue;
            }
            let Some(sessions) = sessions.upgrade() else { return };
            fire_due(&sessions, self, now);
        }
    }

    fn stop(&self) {
        self.state.lock().unwrap().stop = true;
        self.wake.notify_one();
    }
}

/// Broadcasts every held batch that is due at `now`.
fn fire_due(sessions: &Sessions, timers: &Timers, now: Instant) {
    let ids: Vec<SessionId> = {
        let mut st = timers.state.lock().unwrap();
        std::iter::from_fn(|| match st.due.peek() {
            Some(Reverse((at, _))) if *at <= now => st.due.pop().map(|Reverse((_, id))| id),
            _ => None,
        })
        .collect()
    };
    if ids.is_empty() {
        return;
    }
    let mut map = sessions.lock().unwrap();
    for id in ids {
        if let Some(s) = map.get_mut(&id)
            && let Some(chunk) = s.out.due(now)
        {
            s.deliver(chunk);
        }
    }
}

/// Bytes of an output frame before its payload: the session id.
pub const FRAME_HEADER: usize = size_of::<SessionId>();

pub struct Attachment {
    pub info: SessionInfo,
    /// The kitty keyboard flags as of the end of the replay.
    pub kitty_flags: u8,
    /// The history as a ready-to-send output frame (the [`kaava_ipc::encode_output`] layout: the
    /// session id, then the bytes), built in place so the history is copied once. See
    /// [`Self::snapshot`].
    pub replay_frame: Vec<u8>,
    /// Live events after the snapshot. Ends (`recv()` returns `None`) after `Exited`; for a session
    /// that had already exited when attached (`info.alive == false`), it ends at once.
    pub events: UnboundedReceiver<Event>,
    pub subscriber: u64,
}

impl Attachment {
    /// The history replayed on attach: the scrollback as it was when the live stream began.
    pub fn snapshot(&self) -> &[u8] {
        &self.replay_frame[FRAME_HEADER..]
    }
}

enum Subscriber {
    Channel(UnboundedSender<Event>),
    /// A client connection's lane.
    Backlog(Arc<Backlog>, Arc<Lane>),
    /// A paused attachment of a client connection: no output, only `Activity` and `Exited`. Not a
    /// live client: queries in output only it sees are the supervisor's to answer.
    Watch(Watch),
}

impl Subscriber {
    /// Whether output it gets is parsed by a client, which then answers the queries in it.
    fn is_live(&self) -> bool {
        !matches!(self, Subscriber::Watch(_))
    }
}

/// What a paused client is told about its session.
struct Watch {
    backlog: Arc<Backlog>,
    session: SessionId,
    /// `Activity` has been sent (once per pause).
    told: bool,
}

impl Watch {
    /// `Activity` at the first output, `Exited` at the end. False once the connection is gone.
    fn notice(&mut self, ev: &Event) -> bool {
        match ev {
            Event::Output(..) if !self.told => {
                self.told = true;
                self.backlog.send(kaava_ipc::ServerMsg::Activity { session_id: self.session })
            }
            Event::Exited(session_id, exit_code) => {
                self.backlog.send(kaava_ipc::ServerMsg::Exited { session_id: *session_id, exit_code: *exit_code })
            }
            _ => true,
        }
    }
}

/// What [`SessionManager::pause`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Paused {
    /// The paused attachment's subscriber id: resume or detach it with this.
    pub watch: u64,
    /// The stream offset the client's terminal has reached (all it was written of the live
    /// attachment that was paused), if it is known: the caller passes it to
    /// [`SessionManager::resume`].
    pub position: Option<u64>,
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
    /// Output not yet recorded or broadcast (see the module docs).
    out: Coalescer,
    /// Every output byte the program has written.
    produced: u64,
    /// Every output byte delivered (recorded and broadcast): the stream offset of the next one.
    delivered: u64,
    /// Reads the delivered output (see the module docs).
    vt: Scanner,
    kitty: KittyFlags,
    /// Replies owed to queries that reached no client, while there is no writer yet to send them.
    owed: Vec<u8>,
}

impl Session {
    fn new(info: SessionInfo, scrollback_cap: usize) -> Self {
        Self {
            info,
            scrollback: Scrollback::new(scrollback_cap),
            subscribers: HashMap::new(),
            pty: Pty::Starting { kill_requested: false },
            input: None,
            out: Coalescer::new(COALESCE_WINDOW, COALESCE_MAX),
            produced: 0,
            delivered: 0,
            vt: Scanner::default(),
            kitty: KittyFlags::default(),
            owed: Vec::new(),
        }
    }

    /// Stores the session's writer, and sends it the replies owed meanwhile.
    fn start_input(&mut self, input: mpsc::Sender<Vec<u8>>) {
        if !self.owed.is_empty() {
            let _ = input.send(std::mem::take(&mut self.owed));
        }
        self.input = Some(input);
    }

    /// Sends the program the supervisor's replies to its queries.
    fn answer(&mut self, replies: &[u8]) {
        if replies.is_empty() {
            return;
        }
        match &self.input {
            Some(input) => {
                let _ = input.send(replies.to_vec());
            }
            // Only before `spawn` has stored the writer (after exit, nothing is delivered).
            None if self.owed.len() + replies.len() <= OWED_MAX => self.owed.extend_from_slice(replies),
            None => {}
        }
    }

    fn is_starting(&self) -> bool {
        matches!(self.pty, Pty::Starting { .. })
    }

    /// Records a chunk in the scrollback and hands it to every subscriber, following the kitty
    /// flags and answering the queries no subscriber receives (see the module docs).
    fn deliver(&mut self, chunk: Chunk) {
        // Most output: no sequence in it, nor half of one, so nothing to look at.
        if self.vt.is_idle() && memchr::memchr(0x1b, &chunk).is_none() {
            self.send(chunk, Vec::new());
            return;
        }
        enum Mark {
            Reply(Vec<u8>),
            Kitty(u8),
        }
        let mut marks = Vec::new();
        let (scanner, kitty) = (&mut self.vt, &mut self.kitty);
        scanner.scan(&chunk, |at, ev| match ev {
            VtEvent::Query(q) => marks.push((at, Mark::Reply(vt::reply(q, kitty.current())))),
            ev => {
                if kitty.apply(ev) {
                    marks.push((at, Mark::Kitty(kitty.current())));
                }
            }
        });
        if !marks.iter().any(|(_, m)| matches!(m, Mark::Kitty(_))) {
            let replies: Vec<u8> = marks.into_iter().flat_map(|(_, m)| if let Mark::Reply(r) = m { r } else { Vec::new() }).collect();
            self.send(chunk, replies);
            return;
        }
        // Split after each change, so that it reaches subscribers exactly where it happened.
        let id = self.info.session_id;
        let (mut start, mut replies) = (0, Vec::new());
        for (at, mark) in marks {
            match mark {
                Mark::Reply(r) => replies.extend(r),
                Mark::Kitty(flags) => {
                    self.send(Chunk::new(id, &chunk[start..at]), std::mem::take(&mut replies));
                    self.broadcast(Event::Kitty(id, flags));
                    start = at;
                }
            }
        }
        if start < chunk.len() {
            self.send(Chunk::new(id, &chunk[start..]), replies);
        }
    }

    /// Records `chunk` and broadcasts it with `replies`, its queries' answers, which the
    /// supervisor sends the program itself if no live client received it.
    fn send(&mut self, mut chunk: Chunk, replies: Vec<u8>) {
        self.scrollback.push(&chunk);
        self.delivered += chunk.len() as u64;
        chunk.end = self.delivered;
        let replies = Bytes::from(replies);
        chunk.replies = replies.clone();
        self.broadcast(Event::Output(self.info.session_id, chunk));
        if !self.subscribers.values().any(Subscriber::is_live) {
            self.answer(&replies);
        }
    }

    /// The stream offset of the oldest byte the scrollback holds.
    fn ring_start(&self) -> u64 {
        self.delivered.saturating_sub(self.scrollback.len() as u64)
    }

    /// Sends whatever output is held, due or not (before `Exited`).
    fn flush(&mut self) {
        if let Some(chunk) = self.out.take() {
            self.deliver(chunk);
        }
    }

    /// Never blocks: a connection that cannot take more output overruns a lane instead (see
    /// [`Backlog`]); a subscriber whose stream has ended is dropped.
    /// An attachment the backlog dropped (overrun, or its connection gone) owes the replies to
    /// the output it held unwritten: they are sent here, before anything that follows.
    fn broadcast(&mut self, ev: Event) {
        let mut owed = Vec::new();
        self.subscribers.retain(|_, sub| match sub {
            Subscriber::Channel(tx) => tx.send(ev.clone()).is_ok(),
            Subscriber::Backlog(backlog, lane) => {
                let kept = backlog.push(lane, &ev);
                if !kept {
                    owed.extend(lane.take_unanswered());
                }
                kept
            }
            Subscriber::Watch(w) => w.notice(&ev),
        });
        self.answer(&owed);
    }

    /// Removes a subscriber; a lane's unwritten queries are answered (see [`Lane`]).
    fn unsubscribe(&mut self, subscriber: u64) {
        if let Some(Subscriber::Backlog(_, lane)) = self.subscribers.remove(&subscriber) {
            let owed = lane.take_unanswered();
            self.answer(&owed);
        }
    }
}

type Sessions = Arc<Mutex<HashMap<SessionId, Session>>>;

/// The reader thread's output callback.
fn record_output(sessions: &Sessions, timers: &Arc<Timers>, id: SessionId, bytes: &[u8]) {
    record_output_with(sessions, timers, id, bytes, Instant::now);
}

#[cfg(test)]
fn record_output_at(sessions: &Sessions, timers: &Arc<Timers>, id: SessionId, bytes: &[u8], now: Instant) {
    record_output_with(sessions, timers, id, bytes, || now);
}

fn record_output_with(sessions: &Sessions, timers: &Arc<Timers>, id: SessionId, bytes: &[u8], clock: impl FnOnce() -> Instant) {
    let mut map = sessions.lock().unwrap();
    // Read under the lock that every `arm` is made under, so deadlines are armed in the order of
    // their instants (see `Timers::run`), however long the lock was waited for.
    let now = clock();
    if let Some(s) = map.get_mut(&id)
        // If the waiter's drain wait timed out, the reader can still deliver bytes after `Exited`;
        // nothing may follow `Exited`, in the stream or in the scrollback a reattach replays.
        && s.info.alive
    {
        s.produced += bytes.len() as u64;
        match s.out.push(id, now, bytes) {
            Push::Send(chunk) => s.deliver(chunk),
            Push::Hold(Some(due)) => {
                if !timers.arm(sessions, due, id) {
                    s.flush();
                }
            }
            Push::Hold(None) => {}
        }
    }
}

/// The waiter thread's exit callback (runs once, after the output has drained).
fn record_exit(sessions: &Sessions, id: SessionId, code: Option<u32>) {
    let released = {
        let mut map = sessions.lock().unwrap();
        map.get_mut(&id).map(|s| {
            s.flush();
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
    /// Sends held output when it is due.
    timers: Arc<Timers>,
    /// Signalled (with `sessions`) whenever a session stops starting: it runs, or is removed.
    started: Condvar,
    /// Set by `kill_all` under the `sessions` lock; no session is added after that.
    stopping: AtomicBool,
    next_id: AtomicU32,
    next_subscriber: AtomicU64,
    scrollback_cap: usize,
}

impl Drop for SessionManager {
    fn drop(&mut self) {
        self.timers.stop();
    }
}

impl SessionManager {
    pub fn new(scrollback_cap: usize) -> Self {
        Self {
            sessions: Arc::default(),
            timers: Arc::new(Timers::new(false)),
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
            let (sessions, timers) = (Arc::clone(&self.sessions), Arc::clone(&self.timers));
            move |bytes: &[u8]| record_output(&sessions, &timers, id, bytes)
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
                                if let Some(input) = input {
                                    s.start_input(input);
                                }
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

    /// Snapshot and subscription are taken under one lock: nothing lost, nothing duplicated (output
    /// still held by the session's coalescer is in neither the snapshot nor any stream yet, and
    /// reaches the new subscriber with everyone else's). A session that is still starting cannot be attached to: it may yet fail to start, and is
    /// then removed without an `Exited`.
    pub fn attach(&self, id: SessionId) -> Result<Attachment> {
        self.attach_with(id)
    }

    /// As [`Self::attach`], into a client connection's `backlog`: a new lane there holds
    /// `Attached`, the replay, `Exited` if the session has ended, then the live stream. Detach
    /// with the lane's id ([`Lane::id`]).
    pub fn attach_bounded(&self, id: SessionId, backlog: &Arc<Backlog>) -> Result<Arc<Lane>> {
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        Ok(self.open_lane(s, backlog, None))
    }

    /// A new lane of `s` in `backlog`, subscribed if `s` is alive: a catch-up from stream offset
    /// `from` if that is possible (see [`Self::resume`]), else the whole replay.
    fn open_lane(&self, s: &mut Session, backlog: &Arc<Backlog>, from: Option<u64>) -> Arc<Lane> {
        let subscriber = self.next_subscriber.fetch_add(1, Ordering::SeqCst);
        let lane = Lane::new(subscriber, s.info.session_id);
        let (info, kitty, end) = (s.info.clone(), s.kitty.current(), s.delivered);
        match from {
            Some(from) if s.info.alive && from >= s.ring_start() && from <= end => {
                let mut frame = Vec::with_capacity(FRAME_HEADER + (end - from) as usize);
                frame.extend_from_slice(&s.info.session_id.to_le_bytes());
                s.scrollback.append_from((from - s.ring_start()) as usize, &mut frame);
                backlog.open_at(&lane, info, kitty, frame, end, Some(from));
            }
            _ => backlog.open_at(&lane, info, kitty, Self::replay_frame(s), end, None),
        }
        if s.info.alive {
            s.subscribers.insert(subscriber, Subscriber::Backlog(Arc::clone(backlog), Arc::clone(&lane)));
        }
        lane
    }

    /// Pauses a client's attachment to session `id` (a hidden tab): its `live` lane, if it has
    /// one, is closed, and a paused attachment takes its place, all under one lock, so every byte
    /// of output goes either to the lane or after the pause. The client gets no more output, only
    /// `Activity` once (at the first output after the pause) and `Exited` (at once, for a session
    /// that has already ended). Queries in output after the pause, and in what the lane held
    /// unwritten, are answered by the supervisor (unless another client streams the session).
    pub fn pause(&self, id: SessionId, backlog: &Arc<Backlog>, live: Option<&Arc<Lane>>) -> Result<Paused> {
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        let position = live.and_then(|lane| {
            let position = backlog.close(lane);
            s.unsubscribe(lane.id());
            position
        });
        let watch = self.next_subscriber.fetch_add(1, Ordering::SeqCst);
        if s.info.alive {
            s.subscribers.insert(watch, Subscriber::Watch(Watch { backlog: Arc::clone(backlog), session: id, told: false }));
        } else {
            backlog.send(kaava_ipc::ServerMsg::Exited { session_id: id, exit_code: s.info.exit_code });
        }
        Ok(Paused { watch, position })
    }

    /// Resumes a paused attachment (`watch`, from [`Self::pause`]) as a lane of `backlog`,
    /// atomically as an attach: if the client's terminal is at stream offset `from` (the pause's
    /// [`Paused::position`]), the session is alive and the scrollback still holds everything since,
    /// the lane starts with `Attached` (`catch_up`) and only that output; otherwise with `Attached`
    /// and the whole replay. Then live output.
    pub fn resume(&self, id: SessionId, backlog: &Arc<Backlog>, watch: u64, from: Option<u64>) -> Result<Arc<Lane>> {
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        s.subscribers.remove(&watch);
        Ok(self.open_lane(s, backlog, from))
    }

    fn attach_with(&self, id: SessionId) -> Result<Attachment> {
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        let (tx, rx) = unbounded_channel();
        let subscriber = self.next_subscriber.fetch_add(1, Ordering::SeqCst);
        let replay_frame = Self::replay_frame(s);
        // An exited session sends nothing more, so its subscriber's channel ends straight away.
        if s.info.alive {
            s.subscribers.insert(subscriber, Subscriber::Channel(tx));
        }
        Ok(Attachment { info: s.info.clone(), kitty_flags: s.kitty.current(), replay_frame, events: rx, subscriber })
    }

    fn attachable(map: &mut HashMap<SessionId, Session>, id: SessionId) -> Result<&mut Session> {
        let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        if s.is_starting() {
            bail!("session {id} is still starting");
        }
        Ok(s)
    }

    /// The scrollback as an output frame, copied once.
    fn replay_frame(s: &Session) -> Vec<u8> {
        let mut frame = Vec::with_capacity(FRAME_HEADER + s.scrollback.len());
        frame.extend_from_slice(&s.info.session_id.to_le_bytes());
        s.scrollback.append_to(&mut frame);
        frame
    }

    /// Ends an attachment (live, paused or a channel). What a lane still held unwritten is
    /// answered for (see [`Lane`]).
    pub fn detach(&self, id: SessionId, subscriber: u64) {
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
            s.unsubscribe(subscriber);
        }
    }

    /// The kitty keyboard flags of session `id` as of its delivered output (`None`: no such session).
    pub fn kitty_flags(&self, id: SessionId) -> Option<u8> {
        self.sessions.lock().unwrap().get(&id).map(|s| s.kitty.current())
    }

    /// Every output byte session `id` has produced so far (`None`: no such session).
    pub fn output_bytes(&self, id: SessionId) -> Option<u64> {
        self.sessions.lock().unwrap().get(&id).map(|s| s.produced)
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

    /// Sessions with no process (only `alive` matters to these tests), each with `subscribers`.
    fn sessions_without_process(of: impl IntoIterator<Item = (SessionId, Vec<(u64, Subscriber)>)>) -> Sessions {
        let sessions: Sessions = Arc::default();
        add_sessions(&sessions, of);
        sessions
    }

    fn add_sessions(sessions: &Sessions, of: impl IntoIterator<Item = (SessionId, Vec<(u64, Subscriber)>)>) {
        for (id, subscribers) in of {
            let mut s = Session::new(info(id), 1024);
            s.pty = Pty::Released;
            s.subscribers.extend(subscribers);
            sessions.lock().unwrap().insert(id, s);
        }
    }

    fn live_session_without_process(id: SessionId, subscribers: impl IntoIterator<Item = (u64, Subscriber)>) -> Sessions {
        sessions_without_process([(id, subscribers.into_iter().collect())])
    }

    /// A channel subscriber `key`, and its event stream.
    fn subscriber(key: u64) -> ((u64, Subscriber), UnboundedReceiver<Event>) {
        let (tx, rx) = unbounded_channel();
        ((key, Subscriber::Channel(tx)), rx)
    }

    fn out(id: SessionId, s: &str) -> Event {
        Event::Output(id, Chunk::new(id, s.as_bytes()))
    }

    fn drain(rx: &mut UnboundedReceiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    fn sent(p: Push) -> String {
        match p {
            Push::Send(c) => String::from_utf8_lossy(&c).into_owned(),
            held => panic!("expected a send, got {held:?}"),
        }
    }

    const MS: Duration = Duration::from_millis(1);
    const US: Duration = Duration::from_micros(1);

    /// Far apart from each other (more than the window): the arrival times of quiet output.
    fn quiet(t0: Instant, n: u32) -> Instant {
        t0 + COALESCE_WINDOW * 10 * n
    }

    /// The drain wait after exit is bounded, so the reader can deliver bytes after `Exited`. They
    /// must reach neither subscribers nor the scrollback that a reattach replays.
    #[test]
    fn output_delivered_after_exit_is_dropped() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();

        record_output_at(&sessions, &timers, 1, b"before", t0);
        record_exit(&sessions, 1, Some(0));
        record_output_at(&sessions, &timers, 1, b"late", quiet(t0, 1));

        assert_eq!(sessions.lock().unwrap()[&1].scrollback.snapshot(), b"before");
        assert_eq!(rx.try_recv().unwrap(), out(1, "before"));
        assert_eq!(rx.try_recv().unwrap(), Event::Exited(1, Some(0)));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    /// The gate for keystroke echo: output after a quiet period is broadcast before
    /// `record_output` returns, and arms no timer. On this clock no time passes at all, so any
    /// wait would show.
    #[test]
    fn a_lone_chunk_after_quiet_is_sent_at_once_without_a_timer() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"k", t0);
        assert_eq!(drain(&mut rx), vec![out(1, "k")], "the first output was held back");
        record_output_at(&sessions, &timers, 1, b"e", t0 + COALESCE_WINDOW);
        assert_eq!(drain(&mut rx), vec![out(1, "e")], "output a whole window after the last was held back");
        assert!(timers.state.lock().unwrap().due.is_empty(), "a timer was armed for quiet output");
        assert_eq!(sessions.lock().unwrap()[&1].scrollback.snapshot(), b"ke");
    }

    /// Back to back (within the window of the previous chunk): held and merged into one chunk,
    /// sent when the window since the first held chunk has passed, and not before.
    #[test]
    fn back_to_back_chunks_are_merged_until_the_window_has_passed() {
        let mut c = Coalescer::new(MS, 1024);
        let t0 = Instant::now();
        assert_eq!(sent(c.push(1, t0, b"a")), "a", "the first chunk after quiet goes out at once");
        let due = t0 + 100 * US + MS;
        assert_eq!(c.push(1, t0 + 100 * US, b"b"), Push::Hold(Some(due)));
        assert_eq!(c.push(1, t0 + 600 * US, b"c"), Push::Hold(None), "one timer per batch");
        assert_eq!(c.push(1, t0 + 1050 * US, b"d"), Push::Hold(None), "still within the window of the previous chunk");
        assert_eq!(c.due(due - US), None, "sent before its window had passed");
        let batch = c.due(due).expect("not sent when due");
        assert_eq!(&*batch, b"bcd");
        assert_eq!(batch.frame()[..FRAME_HEADER], 1u32.to_le_bytes(), "the batch is a frame of its session");
        assert_eq!(c.due(due + MS), None, "sent twice");
        // Still back to back: the next batch starts at once, with a timer of its own.
        assert_eq!(c.push(1, due + 200 * US, b"e"), Push::Hold(Some(due + 200 * US + MS)));
        // Late timer: a chunk arriving after the deadline goes out with the batch.
        assert_eq!(sent(c.push(1, due + 1300 * US, b"f")), "ef");
        // Quiet again: straight out.
        assert_eq!(sent(c.push(1, due + 1300 * US + MS, b"g")), "g");
        assert_eq!(c.take(), None);
    }

    #[test]
    fn a_held_batch_goes_out_as_soon_as_it_reaches_the_size_cap() {
        let mut c = Coalescer::new(MS, 10);
        let t0 = Instant::now();
        assert_eq!(sent(c.push(1, t0, b"x")), "x");
        assert!(matches!(c.push(1, t0 + US, b"1234"), Push::Hold(Some(_))));
        assert_eq!(c.push(1, t0 + 2 * US, b"5678"), Push::Hold(None));
        assert_eq!(sent(c.push(1, t0 + 3 * US, b"90ab")), "1234567890ab", "not sent at the size cap");
        assert_eq!(c.due(t0 + 10 * MS), None, "the timer of a batch sent early must find nothing");
        assert!(matches!(c.push(1, t0 + 4 * US, b"c"), Push::Hold(Some(_))), "the next batch needs a timer of its own");
    }

    /// The timer sends a held batch to its own session's subscribers only, as that session's
    /// frame, and each session's batch holds only its own output however their chunks interleave.
    #[test]
    fn interleaved_sessions_are_merged_separately() {
        let (sub1, mut rx1) = subscriber(1);
        let (sub2, mut rx2) = subscriber(2);
        let sessions = sessions_without_process([(1, vec![sub1]), (2, vec![sub2])]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        for (i, (id, s)) in [(1, "a"), (2, "A"), (1, "b"), (2, "B"), (1, "c"), (2, "C")].into_iter().enumerate() {
            record_output_at(&sessions, &timers, id, s.as_bytes(), t0 + 10 * US * i as u32);
        }
        assert_eq!((drain(&mut rx1), drain(&mut rx2)), (vec![out(1, "a")], vec![out(2, "A")]));
        fire_due(&sessions, &timers, t0 + 5 * MS);
        let (got1, got2) = (drain(&mut rx1), drain(&mut rx2));
        assert_eq!((got1, got2), (vec![out(1, "bc")], vec![out(2, "BC")]));
        assert_eq!(sessions.lock().unwrap()[&2].scrollback.snapshot(), b"ABC");
    }

    /// Exit sends what is held first: nothing is lost, and nothing follows `Exited`.
    #[test]
    fn exit_sends_held_output_first() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"a", t0);
        record_output_at(&sessions, &timers, 1, b"b", t0 + US);
        record_exit(&sessions, 1, Some(3));
        assert_eq!(drain(&mut rx), vec![out(1, "a"), out(1, "b"), Event::Exited(1, Some(3))]);
        fire_due(&sessions, &timers, t0 + 5 * MS);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    /// What a connection counts for queued output is about what it costs: a held batch keeps no
    /// more allocation than about twice its bytes, however small it is. Claude-like sessions
    /// behind a stalled client queue thousands of small batches, which the cap must bound.
    #[test]
    fn a_held_batch_holds_about_as_much_memory_as_it_counts() {
        let backlog = Arc::new(Backlog::new(1 << 30, 1));
        let lane = Lane::new(1, 1);
        backlog.open(&lane, info(1), 0, kaava_ipc::encode_output(1, b""));
        let sessions = live_session_without_process(1, [(1, Subscriber::Backlog(Arc::clone(&backlog), lane))]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        for i in 0..1000 {
            // A status redraw: a lone chunk, then two more back to back (held, merged, sent).
            let t = quiet(t0, i);
            for (k, n) in [(0, 60), (1, 70), (2, 80)] {
                record_output_at(&sessions, &timers, 1, &[b'x'; 80][..n], t + k * US);
            }
            fire_due(&sessions, &timers, t + 5 * MS);
        }
        let counted = backlog.queued();
        assert_eq!(counted, 1000 * 210);
        let chunks = backlog.take_chunks();
        drop(sessions);
        assert_eq!(chunks.len(), 2000, "not one lone chunk and one held batch per redraw");
        let headers = chunks.len() * FRAME_HEADER;
        let allocated: usize = chunks.into_iter().map(Chunk::into_capacity).sum();
        assert!(allocated <= 2 * counted + headers, "{allocated} bytes allocated for {counted} counted");
    }

    /// A chunk's arrival time is read with the `sessions` lock held, so deadlines are armed in
    /// the order of their instants (the timer thread sleeps until the earliest it has seen, and
    /// relies on none armed meanwhile being earlier).
    #[test]
    fn the_arrival_time_is_read_under_the_sessions_lock() {
        let (sub, _rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let held = std::cell::Cell::new(None);
        record_output_with(&sessions, &timers, 1, b"k", || {
            held.set(Some(sessions.try_lock().is_err()));
            Instant::now()
        });
        assert_eq!(held.get(), Some(true), "the arrival time was read without the lock");
    }

    /// The real timer thread sends a held batch with no further output to push it out.
    #[test]
    fn the_timer_thread_sends_a_held_batch() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(false));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"a", t0);
        record_output_at(&sessions, &timers, 1, b"b", t0);
        assert_eq!(drain(&mut rx), vec![out(1, "a")]);
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        let got = rt.block_on(async { tokio::time::timeout(Duration::from_secs(10), rx.recv()).await });
        assert_eq!(got.expect("the held batch never went out"), Some(out(1, "b")));
        timers.stop();
    }

    /// Through the sessions: output of session 2 that does not fit overruns session 1, which holds
    /// the connection's backlog. Session 1's lane is gone at once, its subscriber entry at its next
    /// output, its channel subscriber carries on, and the PTY reader is never held up.
    #[test]
    fn an_overrun_ends_the_responsible_stream_not_the_arriving_one() {
        let (tx, mut reports) = unbounded_channel();
        let backlog = Arc::new(Backlog::with_reports(10, 4, tx));
        let (free, mut free_rx) = subscriber(12);
        let m = SessionManager::new(1024);
        let sessions = Arc::clone(&m.sessions);
        add_sessions(&sessions, [(1, vec![free]), (2, vec![])]);
        let (big, small) = (m.attach_bounded(1, &backlog).unwrap(), m.attach_bounded(2, &backlog).unwrap());
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"12345678", t0);
        record_output_at(&sessions, &timers, 2, b"xyz", quiet(t0, 1));
        assert!(big.is_stale() && !small.is_stale());
        assert_eq!(reports.try_recv().map(|l| l.session()), Ok(1));
        assert_eq!((backlog.queued_for(&big), backlog.queued_for(&small), backlog.queued()), (0, 3, 3));
        record_output_at(&sessions, &timers, 1, b"more", quiet(t0, 2));
        assert_eq!(sessions.lock().unwrap()[&1].subscribers.len(), 1, "the overrun subscriber is still subscribed");
        assert_eq!(drain(&mut free_rx), vec![out(1, "12345678"), out(1, "more")], "the channel subscriber lost output");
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
        let a = m.attach(7).unwrap();
        assert_eq!(a.replay_frame, kaava_ipc::encode_output(7, b"cdef"));
        assert_eq!(a.snapshot(), b"cdef");
        let backlog = Arc::new(Backlog::new(1, 1));
        let lane = m.attach_bounded(7, &backlog).unwrap();
        assert_eq!((backlog.queued(), backlog.queued_for(&lane)), (4, 4), "the replay counts toward the backlog");
    }

    // Kitty keyboard flags and the queries the supervisor answers (see `vt` and `Session::deliver`).

    fn kitty(id: SessionId, flags: u8) -> Event {
        Event::Kitty(id, flags)
    }

    /// A live session `id` whose writer is the returned receiver (what the supervisor sends the
    /// program), with `subscribers`.
    fn session_with_input(id: SessionId, subscribers: impl IntoIterator<Item = (u64, Subscriber)>) -> (Sessions, mpsc::Receiver<Vec<u8>>) {
        let sessions = live_session_without_process(id, subscribers);
        let (tx, rx) = mpsc::channel();
        sessions.lock().unwrap().get_mut(&id).unwrap().input = Some(tx);
        (sessions, rx)
    }

    fn sent_to_program(rx: &mpsc::Receiver<Vec<u8>>) -> String {
        String::from_utf8(rx.try_iter().flatten().collect()).unwrap()
    }

    #[test]
    fn a_kitty_change_is_sent_in_the_stream_right_after_the_output_that_made_it() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&sessions, &timers, 1, b"a\x1b[>5ub\x1b[<uc", Instant::now());
        assert_eq!(drain(&mut rx), vec![out(1, "a\x1b[>5u"), kitty(1, 5), out(1, "b\x1b[<u"), kitty(1, 0), out(1, "c")]);
        assert_eq!(sessions.lock().unwrap()[&1].scrollback.snapshot(), b"a\x1b[>5ub\x1b[<uc", "the scrollback lost bytes");
    }

    #[test]
    fn output_that_leaves_the_flags_as_they_were_is_sent_whole() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        // A push and a pop in one chunk change the flags twice; `=0u` on empty flags not at all.
        record_output_at(&sessions, &timers, 1, b"x\x1b[=0uy", t0);
        record_output_at(&sessions, &timers, 1, b"\x1b[?1049h\x1b[?1049l", quiet(t0, 1));
        assert_eq!(drain(&mut rx), vec![out(1, "x\x1b[=0uy"), out(1, "\x1b[?1049h\x1b[?1049l")]);
    }

    #[test]
    fn a_sequence_split_between_reads_changes_the_flags_once_where_it_completes() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"\x1b[>", t0);
        record_output_at(&sessions, &timers, 1, b"7u!", quiet(t0, 1));
        assert_eq!(drain(&mut rx), vec![out(1, "\x1b[>"), out(1, "7u"), kitty(1, 7), out(1, "!")]);
    }

    /// The flags an attachment starts with are those of the end of its replay: output the
    /// coalescer still holds is in neither, and its change comes in the live stream.
    #[test]
    fn attach_reports_the_flags_as_of_the_end_of_the_replay() {
        let m = SessionManager::new(1024);
        add_sessions(&m.sessions, [(1, vec![])]);
        m.sessions.lock().unwrap().get_mut(&1).unwrap().info.alive = true;
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"\x1b[>1u", t0);
        record_output_at(&m.sessions, &timers, 1, b"\x1b[>3u", t0 + US); // held
        let mut a = m.attach(1).unwrap();
        assert_eq!((a.snapshot(), a.kitty_flags), (&b"\x1b[>1u"[..], 1));
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        m.attach_bounded(1, &backlog).unwrap();
        let attached = backlog.take_messages();
        assert!(attached[0].contains(r#""kitty_flags":1"#), "{attached:?}");
        fire_due(&m.sessions, &timers, t0 + 5 * MS);
        assert_eq!(drain(&mut a.events), vec![out(1, "\x1b[>3u"), kitty(1, 3)]);
        assert_eq!(m.kitty_flags(1), Some(3));
    }

    /// With no client attached, the supervisor answers DA1, kitty's query (from the flags at that
    /// point in the stream) and DECRQM itself, in the order asked.
    #[test]
    fn queries_that_reach_no_client_are_answered_by_the_supervisor() {
        let (sessions, input) = session_with_input(1, []);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&sessions, &timers, 1, b"\x1b[c\x1b[?u\x1b[>1u\x1b[?u\x1b[?2026$p\x1b[4$p", Instant::now());
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c\x1b[?0u\x1b[?1u\x1b[?2026;0$y\x1b[4;0$y");
    }

    #[test]
    fn queries_that_reach_a_client_are_left_to_it() {
        let (sub, mut rx) = subscriber(1);
        let (sessions, input) = session_with_input(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&sessions, &timers, 1, b"\x1b[c\x1b[?u\x1b[?1$p", Instant::now());
        assert_eq!(sent_to_program(&input), "", "a query was answered twice");
        assert_eq!(drain(&mut rx), vec![out(1, "\x1b[c\x1b[?u\x1b[?1$p")]);
    }

    /// A client whose lane was overrun gets no output, so no query either: it would not answer.
    #[test]
    fn queries_that_reach_only_an_overrun_client_are_answered_by_the_supervisor() {
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = Lane::new(1, 1);
        backlog.open(&lane, info(1), 0, kaava_ipc::encode_output(1, b""));
        backlog.close(&lane);
        let (sessions, input) = session_with_input(1, [(1, Subscriber::Backlog(backlog, lane))]);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&sessions, &timers, 1, b"\x1b[c", Instant::now());
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
    }

    /// Output held by the coalescer is answered for when it is delivered: whoever is attached then
    /// is who receives it.
    #[test]
    fn a_held_query_is_answered_by_whoever_receives_it() {
        let m = SessionManager::new(1024);
        add_sessions(&m.sessions, [(1, vec![])]);
        let (tx, input) = mpsc::channel();
        {
            let mut map = m.sessions.lock().unwrap();
            let s = map.get_mut(&1).unwrap();
            (s.info.alive, s.input) = (true, Some(tx));
        }
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"x", t0);
        record_output_at(&m.sessions, &timers, 1, b"\x1b[c", t0 + US); // held, nobody attached yet
        let a = m.attach(1).unwrap();
        fire_due(&m.sessions, &timers, t0 + 5 * MS);
        assert_eq!(sent_to_program(&input), "", "answered although a client received it");
        m.detach(1, a.subscriber);
        record_output_at(&m.sessions, &timers, 1, b"\x1b[c", quiet(t0, 1));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
    }

    /// Output can arrive before `spawn` has stored the session's writer: the replies wait for it.
    #[test]
    fn replies_owed_before_the_writer_exists_are_sent_once_it_does() {
        let sessions = live_session_without_process(1, []);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&sessions, &timers, 1, b"\x1b[c", Instant::now());
        let (tx, input) = mpsc::channel();
        sessions.lock().unwrap().get_mut(&1).unwrap().start_input(tx);
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
    }

    #[test]
    fn hard_reset_and_screen_switches_are_followed() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"\x1b[>1u\x1b[?1049h\x1b[>4u\x1b[?1049l\x1bc", t0);
        let kitty_events: Vec<_> = drain(&mut rx).into_iter().filter(|e| matches!(e, Event::Kitty(..))).collect();
        assert_eq!(kitty_events, vec![kitty(1, 1), kitty(1, 0), kitty(1, 4), kitty(1, 1), kitty(1, 0)]);
    }

    // Pausing (a hidden tab), stream offsets, and who answers which query.

    /// A manager with live session 1 (no process; a scrollback of `cap` bytes) whose writer is the
    /// returned receiver.
    fn manager_with_input(cap: usize) -> (SessionManager, mpsc::Receiver<Vec<u8>>) {
        let m = SessionManager::new(cap);
        let mut s = Session::new(info(1), cap);
        s.pty = Pty::Released;
        let (tx, rx) = mpsc::channel();
        s.input = Some(tx);
        m.sessions.lock().unwrap().insert(1, s);
        (m, rx)
    }

    const ATTACHED_1: &str = r#"{"type":"attached","session":{"session_id":1,"title":"S01","program":"shell","alive":true,"exit_code":null},"kitty_flags":0}"#;
    const CAUGHT_UP_1: &str = r#"{"type":"attached","session":{"session_id":1,"title":"S01","program":"shell","alive":true,"exit_code":null},"kitty_flags":0,"catch_up":true}"#;
    const ACTIVITY_1: &str = r#"{"type":"activity","session_id":1}"#;

    /// Every chunk knows where it ends in the session's stream (what a resume catches up from),
    /// the pieces a kitty change splits a chunk into included.
    #[test]
    fn every_delivered_chunk_carries_its_stream_offset() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"ab", t0);
        record_output_at(&sessions, &timers, 1, b"c\x1b[>1ud", quiet(t0, 1));
        let ends: Vec<u64> = drain(&mut rx).into_iter().filter_map(|e| if let Event::Output(_, c) = e { Some(c.end()) } else { None }).collect();
        assert_eq!(ends, vec![2, 8, 9]);
    }

    /// One chunk with a kitty change and queries on both sides of it: with a client attached, the
    /// client answers each (it receives every piece), the supervisor none; with none attached, the
    /// supervisor answers each once, in order, with the flags of its own point in the stream.
    #[test]
    fn queries_beside_a_kitty_change_get_exactly_one_reply() {
        let timers = Arc::new(Timers::new(true));
        let (sub, mut rx) = subscriber(1);
        let (sessions, input) = session_with_input(1, [sub]);
        record_output_at(&sessions, &timers, 1, b"\x1b[c\x1b[>5u\x1b[?u", Instant::now());
        assert_eq!(sent_to_program(&input), "", "a query a client received was answered by the supervisor too");
        assert_eq!(drain(&mut rx), vec![out(1, "\x1b[c\x1b[>5u"), kitty(1, 5), out(1, "\x1b[?u")]);
        let (sessions, input) = session_with_input(1, []);
        record_output_at(&sessions, &timers, 1, b"\x1b[?u\x1b[c\x1b[>5u\x1b[?u", Instant::now());
        assert_eq!(sent_to_program(&input), "\x1b[?0u\x1b[?1;2c\x1b[?5u");
    }

    /// A paused tab is no live client: the supervisor answers the queries in output after the
    /// pause, none of that output is queued for the client, and the client is told once per pause
    /// that output came.
    #[test]
    fn a_paused_attachment_gets_activity_once_and_the_supervisor_answers_its_queries() {
        let (m, input) = manager_with_input(1024);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ATTACHED_1.to_string(), "1:".into()]);
        let paused = m.pause(1, &backlog, Some(&lane)).unwrap();
        assert_eq!(paused.position, Some(0), "the client was written the (empty) replay");
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"x\x1b[c", t0);
        record_output_at(&m.sessions, &timers, 1, b"y", quiet(t0, 1));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
        assert_eq!(backlog.take_control(), vec![ACTIVITY_1]);
        assert_eq!(backlog.write(usize::MAX), Vec::<String>::new(), "output was queued for a paused tab");
        // Each pause tells once.
        let lane = m.resume(1, &backlog, paused.watch, paused.position).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![CAUGHT_UP_1.to_string(), "1:x\x1b[cy".into()]);
        m.pause(1, &backlog, Some(&lane)).unwrap();
        record_output_at(&m.sessions, &timers, 1, b"z", quiet(t0, 2));
        record_output_at(&m.sessions, &timers, 1, b"w", quiet(t0, 3));
        assert_eq!(backlog.take_control(), vec![ACTIVITY_1]);
        assert_eq!(sent_to_program(&input), "", "a reply was sent twice");
    }

    /// The straddles of a pause. Output written to the client before the pause is the client's to
    /// answer; output still queued when the pause comes is dropped unwritten, and the supervisor
    /// answers it, once; the client's position is the end of what was written, so the resume
    /// catches it up with exactly the rest: nothing lost, nothing twice.
    #[test]
    fn a_pause_answers_for_what_it_drops_and_resumes_from_what_was_written() {
        let (m, input) = manager_with_input(1024);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"A\x1b[c", t0);
        record_output_at(&m.sessions, &timers, 1, b"B\x1b[?u", quiet(t0, 1));
        assert_eq!(backlog.write(4), vec!["1:A\x1b[c"], "the writer takes A alone");
        let paused = m.pause(1, &backlog, Some(&lane)).unwrap();
        assert_eq!(sent_to_program(&input), "\x1b[?0u", "the query dropped with B was not answered (once)");
        assert_eq!(paused.position, Some(4));
        record_output_at(&m.sessions, &timers, 1, b"C\x1b[c", quiet(t0, 2));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
        m.resume(1, &backlog, paused.watch, paused.position).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ACTIVITY_1.to_string(), CAUGHT_UP_1.into(), "1:B\x1b[?uC\x1b[c".into()]);
        record_output_at(&m.sessions, &timers, 1, b"D\x1b[c", quiet(t0, 3));
        assert_eq!(sent_to_program(&input), "", "live output after the resume is the client's to answer");
        assert_eq!(backlog.write(usize::MAX), vec!["1:D\x1b[c"]);
    }

    /// A resume catches up only when it can, and otherwise replays the whole scrollback, from a
    /// reset: the client's position is unknown (it paused before it was written the replay, or
    /// paused a session it was not attached to), the scrollback no longer holds it, or the session
    /// has ended (the client has shown that on the stale screen).
    #[test]
    fn a_resume_replays_everything_when_it_cannot_catch_up() {
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        // Paused unattached: no position.
        let (m, _input) = manager_with_input(8);
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        record_output_at(&m.sessions, &timers, 1, b"abc", t0);
        let p = m.pause(1, &backlog, None).unwrap();
        assert_eq!(p.position, None);
        assert_eq!(backlog.write(usize::MAX), Vec::<String>::new(), "pausing an unattached session sends nothing");
        m.resume(1, &backlog, p.watch, p.position).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ATTACHED_1.to_string(), "1:abc".into()]);
        // Paused before the replay was written.
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let p = m.pause(1, &backlog, Some(&lane)).unwrap();
        assert_eq!(p.position, None, "a client not yet written its replay may not have reset");
        assert_eq!(backlog.write(usize::MAX), Vec::<String>::new(), "the unwritten replay was not dropped");
        // The scrollback (8 bytes) no longer holds the position.
        record_output_at(&m.sessions, &timers, 1, b"0123456789", quiet(t0, 1));
        let lane = m.resume(1, &backlog, p.watch, Some(3)).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ACTIVITY_1.to_string(), ATTACHED_1.into(), "1:23456789".into()]);
        // Ended.
        let p = m.pause(1, &backlog, Some(&lane)).unwrap();
        assert_eq!(p.position, Some(13));
        record_exit(&m.sessions, 1, Some(7));
        assert_eq!(backlog.take_control(), vec![r#"{"type":"exited","session_id":1,"exit_code":7}"#], "a paused tab was not told of the exit");
        m.resume(1, &backlog, p.watch, p.position).unwrap();
        let written = backlog.write(usize::MAX);
        assert!(written[0].contains(r#""alive":false"#) && !written[0].contains("catch_up"), "{written:?}");
        assert_eq!(written[1..], ["1:23456789".to_string(), r#"{"type":"exited","session_id":1,"exit_code":7}"#.into()]);
        // Pausing a session that has ended tells the client at once.
        m.pause(1, &backlog, None).unwrap();
        assert_eq!(backlog.take_control(), vec![r#"{"type":"exited","session_id":1,"exit_code":7}"#]);
    }

    /// Output an overrun dropped unwritten held a query: the supervisor answers it, once, before the
    /// reply to anything the session writes later (when the session finds its lane gone).
    #[test]
    fn queries_an_overrun_dropped_are_answered_once_before_later_ones() {
        let (m, input) = manager_with_input(1024);
        add_sessions(&m.sessions, [(2, vec![])]);
        m.sessions.lock().unwrap().get_mut(&2).unwrap().info.alive = true;
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(10, 4));
        let (one, _two) = (m.attach_bounded(1, &backlog).unwrap(), m.attach_bounded(2, &backlog).unwrap());
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"\x1b[c", t0);
        record_output_at(&m.sessions, &timers, 2, b"12345678", quiet(t0, 1)); // overruns session 1
        assert!(one.is_stale());
        assert_eq!(sent_to_program(&input), "", "answered before the session knew");
        record_output_at(&m.sessions, &timers, 1, b"\x1b[?u", quiet(t0, 2));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c\x1b[?0u");
        m.detach(1, one.id());
        assert_eq!(sent_to_program(&input), "", "answered twice");
    }

    /// The same when the session writes nothing more: the connection detaches the overrun lane
    /// (`Conn::overrun`), which answers it.
    #[test]
    fn queries_an_overrun_dropped_are_answered_when_it_is_detached() {
        let (m, input) = manager_with_input(1024);
        add_sessions(&m.sessions, [(2, vec![])]);
        m.sessions.lock().unwrap().get_mut(&2).unwrap().info.alive = true;
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(10, 4));
        let one = m.attach_bounded(1, &backlog).unwrap();
        m.attach_bounded(2, &backlog).unwrap();
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"\x1b[c", t0);
        record_output_at(&m.sessions, &timers, 2, b"12345678", quiet(t0, 1));
        m.detach(1, one.id());
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
        record_output_at(&m.sessions, &timers, 1, b"x", quiet(t0, 2));
        assert_eq!(sent_to_program(&input), "");
    }

    /// Detaching (a client closing a tab, or its connection dropping) drops what its lane held
    /// unwritten; the queries in it are answered.
    #[test]
    fn detaching_answers_the_queries_its_lane_dropped() {
        let (m, input) = manager_with_input(1024);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        record_output_at(&m.sessions, &timers, 1, b"\x1b[c", Instant::now());
        assert_eq!(sent_to_program(&input), "");
        backlog.close(&lane);
        m.detach(1, lane.id());
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
    }


}
