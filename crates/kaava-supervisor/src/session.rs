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
//! # Output frames end on whole characters
//!
//! No delivered chunk ends inside a UTF-8 sequence: a read that does (ConPTY's reads end wherever
//! its pipe is) keeps the incomplete character's first bytes back, and the next read starts with
//! them ([`partial_utf8_tail`]; at exit they go out as they are, before `Exited`). Everything a
//! client is sent is made of whole chunks (live frames, merged frames, catch-ups from the
//! scrollback at chunk ends) or is a snapshot, so no frame splits a character either. xterm.js
//! 6.0.0's decoder drops a character split between two writes after a continuation byte 0x80
//! (`Utf8ToUtf32.decode`): … – — • ‘ ’ “ ” and the ZWJ (apps/desktop/src/utf8-split.test.ts). The
//! held bytes have no stream offset until they are delivered, so offsets and catch-ups are exact.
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
//! - **Queries** (DA1, kitty's `CSI ? u`, DECRQM, CPR, DSR 5; their 8-bit forms too, as xterm.js
//!   reads them). Under the bundled OpenConsole the console host
//!   no longer answers them, and an app that waits for an answer stalls (Claude Code waits 2 s for
//!   DA1 at startup) unless the terminal does. Exactly one reply each: a query in output that
//!   reaches a live subscriber is answered by that client's terminal; one that reaches none (no
//!   client attached, or only overrun ones) is answered by the supervisor, at once, with the reply
//!   in [`crate::vt::reply`]: xterm.js's own, read from the session's engine at the query's point
//!   in the stream (each reply is computed when its chunk is delivered, whoever sends it later).
//!   Delivery and attach both run under the `sessions` lock, so every
//!   batch is either in the replay a client attaches with (whose queries clients never answer) or
//!   in its live stream, never both. A hidden attachment that is *held* (see below) is no live
//!   client: output that reaches only held (or overrun) attachments is answered by the
//!   supervisor. Output queued toward a client but dropped before it was written (the attachment
//!   was held, detached or overrun, or the connection dropped) carries its replies
//!   ([`Chunk::replies`]) and is answered by the supervisor when it is dropped ([`Lane`]): only
//!   what was written to the socket is the client's. What a client receives but never parses (its
//!   connection drops with the output in flight) goes unanswered: the app's own timeout applies,
//!   as with a terminal closed mid-query. The colours (OSC 10/11), DA2, the window reports
//!   (`CSI 14/16/18 t`) and DECRQSS are still not answered while no client streams the session.
//!   With several clients attached, each answers. Whether OSC 7501 is read ([`crate::vt::STATUS_REPLY`]) is
//!   the supervisor's own to answer, always.
//!   The order of replies is kept among the supervisor's own, and among each client's; across a
//!   hold, a client's reply to a query it was sent before the hold can reach the program after
//!   the supervisor's reply to a later query (the client parses at its own pace).
//!
//! # Hidden attachments: streamed while light, held while heavy
//!
//! A client's `pause` says it does not show the session (a hidden tab,
//! [`SessionManager::pause`]). The attachment keeps streaming, as a shown one does, while the
//! session's output stays light, so the client's terminal answers its queries live (an app
//! starting up asks several, and waits for the answers); only a heavy producer costs the client
//! enough to be worth holding. The supervisor decides per session, at each delivered chunk
//! ([`HiddenPolicy`]: a token bucket of [`HIDDEN_RATE`] with bursts of [`HIDDEN_BURST`]): a session
//! that goes over it is *heavy* for [`HIDDEN_HOLD_OFF`] after, and its hidden attachments are held
//! (their lanes closed, exactly as a pause was first built: no output, `Activity` once, `Exited`).
//! At the first chunk once it is light again, each held attachment streams again from where its
//! client's terminal is, atomically, with a catch-up ([`Backlog::open_at`]: `Attached` with
//! `catch_up`, the output it missed), then live output. A session streams to hidden attachments
//! for its first [`STARTUP_GRACE`] whatever it writes (a program starting up asks its queries
//! then). Both transitions run under the `sessions` lock with the delivery: every byte goes to the
//! lane before the hold, to the catch-up, or live after it, exactly once.
//!
//! # Signals
//!
//! The scanner also keeps what the output says about the session (`vt::OutputSignals`: title,
//! cursor, progress, bells), read after each delivered chunk that may change it, and settled and
//! coalesced by the session's [`Settler`] (`crate::signals`: held 300 ms, at most 4 a second).
//! Each message goes to every connection that watches signals ([`SessionManager::watch_signals`],
//! the client's `watch_signals`), whether or not it is attached to the session. A change that
//! must still settle arms the manager's signals timer ([`SignalTimers`]), a thread of its own, so
//! that the coalescing timer's high-resolution sleeps are never delayed by it; with nothing
//! changing, nothing is armed.
//!
//! # The session's terminal: a headless VT
//!
//! Every session keeps its terminal state in an [`Engine`] (`crate::engine`): screen, history,
//! modes, cursor and title, as xterm.js would hold them after the same output. It is fed in
//! [`Session::send`], under the `sessions` lock, at the same point as the scrollback and in the
//! same pieces subscribers are sent: each delivered chunk (a coalesced batch, split only where a
//! kitty change splits it), nothing added, nothing fed twice, so its state is exactly the stream up
//! to `delivered` and anything read from it under the lock (a snapshot, a cursor position) is
//! atomic with the subscriptions. Plain lines (printed text and CR LF, nothing that wraps) may be
//! held back unparsed and the oldest of a long run dropped (`Engine::feed_deferred`), until
//! something reads the engine: a snapshot settles it first, a query's reply is read after a
//! `feed` up to the query, a resize settles it. The engine ends xterm.js's "print run" at the end of each feed,
//! as xterm.js does at the end of each write; a client's writes are WebSocket frames, which the
//! backlog may merge from several chunks, so this boundary can differ from a client's (in what a
//! wide char cut in two at a feed's end leaves behind, see `Engine::feed`). A resize reaches the
//! engine after the output held so far (`SessionManager::resize`), as the client resizes xterm.js
//! before it sends the resize.
//!
//! An engine that panics is contained (`catch_unwind`): it is dropped, the failure is logged
//! once (`supervisor.log`), and the session goes on without it, replayed from its raw scrollback as
//! before the engine existed (losing modes set before the ring's start, for that session only).
//! A panic under the `sessions` lock would otherwise poison it and end every session.
//!
//! # Stream offsets
//!
//! Every delivered byte has an offset in the session's stream ([`Chunk::end`]). A connection's
//! backlog knows how far it has written each attachment ([`Backlog::close`], [`Lane::position`]),
//! so when a held attachment streams again (by itself, or because the client shows it:
//! [`SessionManager::resume`]) and the raw scrollback still holds everything since, only that is
//! sent (a catch-up), if it is at most [`CATCH_UP_MAX`]; otherwise a snapshot of the screen
//! (`Attached` with its size), as for any attach or resync. The raw scrollback is only that ring of
//! recent output (`main.rs` `RAW_RING`, 512 KiB) and a session's replay after its engine failed.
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

use alacritty_terminal::grid::Dimensions;
use anyhow::{Result, anyhow, bail};
use bytes::Bytes;
use kaava_ipc::{AgentLink, LinkState, Program, RestoreMode, Restored, SavedScreen, SessionId, SessionInfo};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

pub use crate::backlog::{Backlog, Lane};
use crate::{
    compose::{self, Draft, Recipient, Rule, Verdict},
    engine::Engine,
    peek,
    pty::{self, PtyHandles, SpawnSpec},
    scrollback::Scrollback,
    signals::{Facts, Message, Settler, Teller},
    agents::claude::{self as claude_agent, link::Change as LinkChange},
    state::{OpenError, Store, records, restore, saver::Schedule, snapshots},
    timeline::{
        self,
        capture::{Capture, Trigger},
    },
    view,
    vt::{self, KittyFlags, Query, Scanner, VtEvent, XtermModes},
};

/// A catch-up larger than this is sent as a snapshot instead: 10 000 lines of snapshot parse in
/// about 10 ms in xterm.js, 256 KiB of raw output in about 3 ms, 4 MiB in 36-45 ms.
pub const CATCH_UP_MAX: u64 = 256 * 1024;

/// Most reply bytes kept for a session whose writer does not exist yet (a few queries' worth).
const OWED_MAX: usize = 4096;

/// The output rate (bytes per second) under which a session streams to hidden attachments. A
/// hidden xterm.js parses 1 MiB in about 15-25 ms, so this costs the UI at most about 0.5 % of a
/// core per hidden tab; the 3.7 MiB/s flood that made hiding worth it is 30 times more, and an
/// active Claude Code session is well under it (`kaava-loadgen claude-like`: about 2 KiB/s; a
/// real one's busiest redraws: tens of KiB/s, in bursts).
pub const HIDDEN_RATE: u64 = 128 * 1024;
/// What a session may write at once on top of [`HIDDEN_RATE`] (the bucket's size: half a second
/// at the rate) before it counts as heavy: a full-screen redraw or a burst of startup output.
pub const HIDDEN_BURST: u64 = 64 * 1024;
/// A session that went over the rate is heavy until it has stayed under it this long: a held
/// attachment then streams again (at the session's next output), and a flood that pauses for a
/// moment between bursts is not caught up and held again every time.
pub const HIDDEN_HOLD_OFF: Duration = Duration::from_secs(1);
/// A new session streams to hidden attachments for this long, however much it writes: a program
/// starting up (Claude Code, nvim, fish, a WSL distribution) asks its queries in its first second
/// or two, often in its biggest burst of output, and a user may switch away meanwhile.
pub const STARTUP_GRACE: Duration = Duration::from_secs(2);

/// When a session's hidden attachments stream and when they are held (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiddenPolicy {
    /// Bytes per second.
    pub rate: u64,
    pub burst: u64,
    pub hold_off: Duration,
    pub grace: Duration,
}

impl Default for HiddenPolicy {
    fn default() -> Self {
        Self { rate: HIDDEN_RATE, burst: HIDDEN_BURST, hold_off: HIDDEN_HOLD_OFF, grace: STARTUP_GRACE }
    }
}

impl HiddenPolicy {
    /// A hidden attachment is held as soon as its session writes anything, and never streams
    /// again until the client shows it (tests of holding itself).
    pub const ALWAYS_HOLD: Self = Self { rate: 0, burst: 0, hold_off: Duration::MAX, grace: Duration::ZERO };
}

/// A token bucket over a session's delivered output (see [`HiddenPolicy`]).
#[derive(Debug, Default)]
struct Meter {
    tokens: f64,
    at: Option<Instant>,
    /// When output last went over the rate.
    over_at: Option<Instant>,
}

impl Meter {
    fn note(&mut self, p: &HiddenPolicy, n: usize, now: Instant) {
        let burst = p.burst as f64;
        let tokens = match self.at {
            None => burst,
            Some(at) => (self.tokens + p.rate as f64 * now.saturating_duration_since(at).as_secs_f64()).min(burst),
        };
        self.at = Some(self.at.map_or(now, |at| at.max(now)));
        if n as f64 <= tokens {
            self.tokens = tokens - n as f64;
        } else {
            self.tokens = 0.0;
            self.over_at = Some(self.over_at.map_or(now, |t| t.max(now)));
        }
    }
}

/// Subscriber keys and lane ids: unique in the process, so a lane opened by a session itself (a
/// held attachment streaming again) never takes an id a connection still knows.
static NEXT_KEY: AtomicU64 = AtomicU64::new(1);

fn next_key() -> u64 {
    NEXT_KEY.fetch_add(1, Ordering::SeqCst)
}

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

    /// The same chunk, with the supervisor's `replies` to the queries in it.
    #[cfg(test)]
    pub(crate) fn with_replies(mut self, replies: &[u8]) -> Self {
        self.replies = Bytes::copy_from_slice(replies);
        self
    }

    /// The same chunk, as if delivered with stream offset `end`.
    #[cfg(test)]
    pub(crate) fn ending_at(mut self, end: u64) -> Self {
        self.end = end;
        self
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
    /// The output from here on is for this size (`cols`, `rows`): a phone's (Kaava Remote), or the
    /// PC's again.
    Sized(SessionId, u16, u16, bool),
    /// The last event of a session: its subscribers' channels close right after it. Its code, and
    /// whether Kaava ended it (`Session::killed`).
    Exited(SessionId, Option<u32>, bool),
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
            s.deliver(chunk, now);
        }
    }
}

/// When each session's signals must be looked at again (see the module docs): one thread for every
/// session of a manager, started on first use. It waits on a condvar with a timeout, so a deadline
/// armed while it waits for a later one wakes it (signals are settled to within the system tick,
/// about 15.6 ms, which is plenty for a 300 ms hold).
struct SignalTimers {
    sessions: Weak<Mutex<HashMap<SessionId, Session>>>,
    state: Mutex<TimerState>,
    wake: Condvar,
    /// Tests: no thread; they fire due checks themselves ([`fire_signals`]).
    manual: bool,
}

impl SignalTimers {
    fn new(sessions: &Sessions, manual: bool) -> Self {
        Self { sessions: Arc::downgrade(sessions), state: Mutex::default(), wake: Condvar::new(), manual }
    }

    /// Called with `sessions` locked. False if no timer thread could be started.
    fn arm(self: &Arc<Self>, at: Instant, id: SessionId) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.stop {
            return false;
        }
        if !st.started && !self.manual {
            let timers = Arc::clone(self);
            if std::thread::Builder::new().name("signals".into()).spawn(move || timers.run()).is_err() {
                return false;
            }
            st.started = true;
        }
        st.due.push(Reverse((at, id)));
        drop(st);
        self.wake.notify_one();
        true
    }

    fn run(&self) {
        loop {
            let ids: Vec<SessionId> = {
                let mut st = self.state.lock().unwrap();
                loop {
                    if st.stop {
                        return;
                    }
                    let now = Instant::now();
                    match st.due.peek() {
                        Some(Reverse((at, _))) if *at <= now => break,
                        Some(Reverse((at, _))) => {
                            let wait = *at - now;
                            st = self.wake.wait_timeout(st, wait).unwrap().0;
                        }
                        None => st = self.wake.wait(st).unwrap(),
                    }
                }
                let now = Instant::now();
                std::iter::from_fn(|| match st.due.peek() {
                    Some(Reverse((at, _))) if *at <= now => st.due.pop().map(|Reverse((_, id))| id),
                    _ => None,
                })
                .collect()
            };
            let Some(sessions) = self.sessions.upgrade() else { return };
            fire_signals(&sessions, &ids, Instant::now());
        }
    }

    fn stop(&self) {
        self.state.lock().unwrap().stop = true;
        self.wake.notify_one();
    }
}

/// Peek's deadlines ([`crate::peek`]) for every session of a manager, and the thread that sends
/// their frames: one, started at the first deadline armed. It waits only for armed deadlines, and
/// with none (no peek open, or every peeked session quiet) for nothing: no timer, no wakeup. A
/// frame's grid is copied under the `sessions` lock; its runs are built and sent off it.
struct PeekTimers {
    sessions: Weak<Mutex<HashMap<SessionId, Session>>>,
    state: Mutex<PeekState>,
    wake: Condvar,
    /// Tests: no thread; they fire due frames themselves ([`Self::fire`]).
    manual: bool,
    /// Frames sent (tests, and gate A8's counter).
    frames: AtomicU64,
    /// How long each frame held the `sessions` lock (gate A8): the whole hold (the engine settled,
    /// then its grid copied), and the copy alone. With `KAAVA_PEEK_STATS=1` (the perf harness's
    /// echo runs) a line on stderr for each says how they went when the last peek closes.
    lock: Mutex<peek::LockTimes>,
    copy: Mutex<peek::LockTimes>,
}

/// Whether the supervisor reports Peek's times under the lock (`KAAVA_PEEK_STATS=1`), read once.
fn peek_stats_wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KAAVA_PEEK_STATS").is_some_and(|v| v == "1"))
}

#[derive(Default)]
struct PeekState {
    book: peek::Book,
    started: bool,
    stop: bool,
}

impl PeekTimers {
    fn new(sessions: &Sessions, manual: bool) -> Self {
        Self { sessions: Arc::downgrade(sessions), state: Mutex::default(), wake: Condvar::new(), manual, frames: AtomicU64::new(0), lock: Mutex::default(), copy: Mutex::default() }
    }

    /// The last peek has closed: the times under the lock reported (`KAAVA_PEEK_STATS=1`).
    fn closed(&self) {
        let lines = [self.lock.lock().unwrap().take("a frame under the session lock"), self.copy.lock().unwrap().take("its grid copied")];
        for line in lines.into_iter().flatten().filter(|_| peek_stats_wanted()) {
            eprintln!("{line}, {} sent in all", self.frames.load(Ordering::Relaxed));
        }
    }

    /// Session `id`'s output is at `delivered` (`sessions` locked): its peeks behind it are due a
    /// frame, the thread started if it has not been.
    fn output(self: &Arc<Self>, id: SessionId, delivered: u64, now: Instant) {
        let mut st = self.state.lock().unwrap();
        if st.stop || st.book.output(id, delivered, now).is_none() {
            return;
        }
        if !st.started && !self.manual {
            let timers = Arc::clone(self);
            if std::thread::Builder::new().name("peek".into()).spawn(move || timers.run()).is_err() {
                return;
            }
            st.started = true;
        }
        drop(st);
        self.wake.notify_one();
    }

    fn run(&self) {
        loop {
            {
                let mut st = self.state.lock().unwrap();
                loop {
                    if st.stop {
                        return;
                    }
                    let now = Instant::now();
                    match st.book.next_due() {
                        Some(at) if at <= now => break,
                        Some(at) => st = self.wake.wait_timeout(st, at - now).unwrap().0,
                        None => st = self.wake.wait(st).unwrap(),
                    }
                }
            }
            let Some(sessions) = self.sessions.upgrade() else { return };
            self.fire(&sessions, Instant::now());
        }
    }

    /// Sends every frame due at `now`: the grids copied under the `sessions` lock, the frames
    /// built and sent after it is let go. How many were sent.
    fn fire(&self, sessions: &Sessions, now: Instant) -> usize {
        let mut took = Vec::new();
        let due = {
            let mut map = sessions.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            st.book.take_due(now, |id| {
                let s = map.get_mut(&id)?;
                let t = Instant::now();
                let grid = s.with_engine("peek", |e| {
                    e.settle();
                    let c = Instant::now();
                    (timeline::frame::Grid::copy(e), c.elapsed())
                });
                let (grid, copy) = grid?;
                took.push((t.elapsed(), copy));
                Some((s.delivered, grid))
            })
        };
        if !took.is_empty() {
            let (mut lock, mut copied) = (self.lock.lock().unwrap(), self.copy.lock().unwrap());
            for (hold, copy) in took {
                lock.record(hold);
                copied.record(copy);
            }
        }
        let mut sent = 0;
        for (sink, id, grid) in due {
            if sink.send(id, &grid) {
                sent += 1;
            }
        }
        self.frames.fetch_add(sent as u64, Ordering::Relaxed);
        sent
    }

    fn stop(&self) {
        self.state.lock().unwrap().stop = true;
        self.wake.notify_one();
    }
}

/// A phone holds a session's size (Kaava Remote).
struct Hold {
    /// Its connection's key.
    conn: usize,
    /// The size the PC last asked for: what it gets back.
    pc: (u16, u16),
}

/// Kaava Remote's views ([`view::Book`]) and the thread that makes their pictures: started by the
/// first view, and waiting for the earliest deadline only (none open or all quiet: for nothing).
/// Lock order: `sizing`, `sessions`, then `state`.
struct ViewTimers {
    /// Held over a change of size, terminal state and console both, so two never cross.
    sizing: Mutex<()>,
    sessions: Weak<Mutex<HashMap<SessionId, Session>>>,
    state: Mutex<ViewState>,
    wake: Condvar,
    /// Tests: no thread; they fire due pictures themselves ([`Self::fire`]).
    manual: bool,
}

#[derive(Default)]
struct ViewState {
    book: view::Book,
    /// The sessions whose phone has gone, and when their size goes back to the PC.
    restore: HashMap<SessionId, Instant>,
    grace: Option<Duration>,
    started: bool,
    stop: bool,
}

impl ViewTimers {
    fn new(sessions: &Sessions, manual: bool) -> Self {
        Self { sizing: Mutex::default(), sessions: Arc::downgrade(sessions), state: Mutex::default(), wake: Condvar::new(), manual }
    }

    /// `f` on the book; if it says a picture is due sooner, the thread is told (and started).
    fn with(self: &Arc<Self>, f: impl FnOnce(&mut view::Book) -> bool) {
        self.with_state(|st| f(&mut st.book));
    }

    fn with_state(self: &Arc<Self>, f: impl FnOnce(&mut ViewState) -> bool) {
        let mut st = self.state.lock().unwrap();
        if st.stop || !f(&mut st) {
            return;
        }
        if !st.started && !self.manual {
            let timers = Arc::clone(self);
            if std::thread::Builder::new().name("view".into()).spawn(move || timers.run()).is_err() {
                return;
            }
            st.started = true;
        }
        drop(st);
        self.wake.notify_one();
    }

    fn run(&self) {
        loop {
            {
                let mut st = self.state.lock().unwrap();
                loop {
                    if st.stop {
                        return;
                    }
                    let now = Instant::now();
                    match st.book.next_due().into_iter().chain(st.restore.values().copied()).min() {
                        Some(at) if at <= now => break,
                        Some(at) => st = self.wake.wait_timeout(st, at - now).unwrap().0,
                        None => st = self.wake.wait(st).unwrap(),
                    }
                }
            }
            let Some(sessions) = self.sessions.upgrade() else { return };
            let now = Instant::now();
            let back: Vec<_> = self.state.lock().unwrap().restore.extract_if(|_, at| *at <= now).collect();
            for (id, _) in back {
                self.give_back(&sessions, id);
            }
            self.fire(&sessions, now);
        }
    }

    /// Session `id`'s console and terminal state to `cols` x `rows`, its clients told in the stream;
    /// `hold` after it. `sizing` held by the caller.
    fn apply(&self, sessions: &Sessions, id: SessionId, (cols, rows): (u16, u16), hold: Option<Hold>) {
        let handles = {
            let mut map = sessions.lock().unwrap();
            let Some(s) = map.get_mut(&id) else { return };
            let phone = hold.is_some();
            s.hold = hold;
            let handles = if let Pty::Running(h) = &s.pty { Some(Arc::clone(h)) } else { None };
            if handles.is_some() {
                s.resize_engine(cols, rows, Instant::now());
                s.size = (cols, rows);
            }
            let (cols, rows) = s.size;
            s.broadcast(Event::Sized(id, cols, rows, phone));
            handles
        };
        // See `PtyHandles`: never with `sessions` held.
        if let Some(Err(e)) = handles.map(|h| h.resize(cols, rows)) {
            eprintln!("session {id} could not be resized: {e:#}");
        }
    }

    /// Session `id`'s size is the PC's again (nothing if no phone holds it).
    fn give_back(&self, sessions: &Sessions, id: SessionId) {
        let _one = self.sizing.lock().unwrap();
        self.state.lock().unwrap().restore.remove(&id);
        let pc = sessions.lock().unwrap().get(&id).and_then(|s| Some(s.hold.as_ref()?.pc));
        if let Some(pc) = pc {
            self.apply(sessions, id, pc, None);
        }
    }

    /// Makes and sends every picture due at `now`: the rows copied under the `sessions` lock, built
    /// and compared after it is let go.
    fn fire(&self, sessions: &Sessions, now: Instant) {
        let shots: Vec<_> = {
            let mut map = sessions.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            let mut shots = Vec::new();
            for job in st.book.due(now) {
                let shot = map.get_mut(&job.id).and_then(|s| {
                    let (delivered, phone) = (s.delivered, s.hold.is_some());
                    s.with_engine("view", |e| {
                        e.settle();
                        view::shoot(e, job.want, delivered, phone)
                    })
                });
                match shot {
                    Some(raw) => shots.push((job, raw)),
                    None => st.book.gone(job),
                }
            }
            shots
        };
        for (job, raw) in shots {
            let lines = raw.build();
            let send = self.state.lock().unwrap().book.made(job, &raw, lines, now);
            if let Some((sink, m)) = send {
                sink.send_msg(m);
            }
        }
    }

    fn stop(&self) {
        self.state.lock().unwrap().stop = true;
        self.wake.notify_one();
    }
}

/// When sessions' screens are saved (`state::saver`'s schedule), and the thread that saves them:
/// one for a manager with a state database, started at the first output. It waits for the
/// earliest deadline only; with nothing dirty it waits for nothing (no timer, no wakeup). The
/// snapshot is taken under the `sessions` lock; compressing, sealing and writing it are the state
/// thread's (`snapshots::store`).
pub struct SaveTimers {
    sessions: Weak<Mutex<HashMap<SessionId, Session>>>,
    store: Arc<Store>,
    state: Mutex<SaveState>,
    wake: Condvar,
    /// Signalled when the thread has nothing armed and waits for work (`flush` waits for it).
    idle: Condvar,
    /// Told each turn end and each frame stored (the timeline's hub: its live events and git
    /// points; the review cards plan, §2.5).
    timeline_note: std::sync::OnceLock<TimelineHook>,
}

/// Told what the timeline's capture saw ([`timeline::hub::Note`]): a turn end under the `sessions`
/// lock (it must only hand the work on), a frame stored on the state thread.
pub type TimelineHook = Arc<dyn Fn(timeline::hub::Note) + Send + Sync>;

#[derive(Default)]
struct SaveState {
    schedule: Schedule,
    /// The deadline the thread waits for (`None`: none).
    armed: Option<Instant>,
    started: bool,
    stop: bool,
    /// Whether screens are saved at all (the restore mode is Tabs and screens).
    on: bool,
    /// Sessions whose screen is never saved ("Don't save this tab's screen").
    off: std::collections::HashSet<SessionId>,
    /// Times the thread woke (tests, and gate E2: none while nothing is dirty).
    wakeups: u64,
    /// Screens taken (at a deadline, at an exit or at a flush).
    saves: u64,
    /// The timeline's capture of each session that keeps one (agent tabs; shell tabs where their
    /// project says): its deadlines ride this thread's (the review plan's §2.5).
    timeline: HashMap<SessionId, Capture>,
    /// Timeline frames taken (tests, and gates V2 and V4).
    frames: u64,
}

impl SaveState {
    /// Session `id`'s capture, if it keeps a timeline and its screen is saved now.
    fn capture(&mut self, id: SessionId) -> Option<&mut Capture> {
        if !self.on || self.off.contains(&id) {
            return None;
        }
        self.timeline.get_mut(&id)
    }

    /// The earliest deadline: a screen to save or a timeline frame (`None`: nothing armed).
    fn next(&self) -> Option<Instant> {
        let frames = if self.on { self.timeline.iter().filter(|(id, _)| !self.off.contains(id)).filter_map(|(_, c)| c.deadline()).min() } else { None };
        match (self.schedule.next(), frames) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Session `id`'s earliest deadline.
    fn deadline(&self, id: SessionId) -> Option<Instant> {
        let frame = if self.on && !self.off.contains(&id) { self.timeline.get(&id).and_then(Capture::deadline) } else { None };
        match (self.schedule.deadline(id), frame) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// The timeline frames due at `now`, by session.
    fn frames_due(&mut self, now: Instant) -> Vec<(SessionId, Trigger)> {
        let ids: Vec<SessionId> = self.timeline.iter().filter(|(_, c)| c.deadline().is_some_and(|at| at <= now)).map(|(id, _)| *id).collect();
        let mut due = Vec::new();
        for id in ids {
            while let Some(t) = self.capture(id).and_then(|c| c.due(now)) {
                due.push((id, t));
            }
        }
        due
    }
}

impl SaveTimers {
    fn new(sessions: &Sessions, store: Arc<Store>, on: bool) -> Self {
        let state = SaveState { on, ..SaveState::default() };
        Self { sessions: Arc::downgrade(sessions), store, state: Mutex::new(state), wake: Condvar::new(), idle: Condvar::new(), timeline_note: std::sync::OnceLock::new() }
    }

    /// A new session (`sessions` locked); `screen`: its screen is saved (its project's default);
    /// `timeline`: it keeps a timeline (its project's default for its kind of tab).
    fn added(&self, id: SessionId, screen: bool, timeline: bool) {
        let mut st = self.state.lock().unwrap();
        if !screen {
            st.off.insert(id);
        }
        if timeline {
            st.timeline.insert(id, Capture::default());
        }
        let saves = st.on && screen;
        st.schedule.add(id, saves);
    }

    /// Saving turned on or off for one session.
    fn set_session(&self, id: SessionId, screen: bool) {
        let mut st = self.state.lock().unwrap();
        if screen {
            st.off.remove(&id);
        } else {
            st.off.insert(id);
        }
        let saves = st.on && screen;
        st.schedule.set_saves(id, saves);
    }

    fn removed(&self, id: SessionId) {
        let mut st = self.state.lock().unwrap();
        st.schedule.remove(id);
        st.off.remove(&id);
        st.timeline.remove(&id);
    }

    /// Output delivered up to stream offset `delivered` (`sessions` locked): its deadline, armed
    /// if it is earlier than the one the thread waits for.
    fn output(self: &Arc<Self>, id: SessionId, now: Instant, heavy: bool, delivered: u64) {
        let mut st = self.state.lock().unwrap();
        st.schedule.output(id, now, heavy);
        if let Some(c) = st.capture(id) {
            c.output(delivered, now);
        }
        self.arm(st, id);
    }

    /// The user typed `bytes` into session `id` (`sessions` locked): a prompt's frame may come due.
    fn input(self: &Arc<Self>, id: SessionId, bytes: &[u8], now: Instant) {
        let mut st = self.state.lock().unwrap();
        let Some(c) = st.capture(id) else { return };
        c.input(bytes, now);
        self.arm(st, id);
    }

    /// Session `s`'s signals settled at `now` (`sessions` locked): a turn end or a Needs you
    /// takes its frame at once.
    fn phase(&self, s: &mut Session, facts: &Facts, now: Instant) {
        let phase = crate::agents::phase_of(&s.info, facts);
        let due = self.state.lock().unwrap().capture(s.info.session_id).and_then(|c| c.phase(phase, now));
        if let Some(trigger) = due {
            self.take_frame(s, trigger, now);
        }
    }

    /// Takes session `s`'s timeline frame for `trigger` (`sessions` locked): only the visible
    /// grid is copied here; the state thread builds, seals and writes it
    /// (`timeline::store::store`), if it may be written then.
    fn take_frame(&self, s: &mut Session, trigger: Trigger, now: Instant) {
        let id = s.info.session_id;
        if self.state.lock().unwrap().capture(id).is_none() {
            return;
        }
        let grid = s.with_engine("timeline", |e| {
            e.settle();
            timeline::frame::Grid::copy(e)
        });
        {
            let mut st = self.state.lock().unwrap();
            if let Some(c) = st.capture(id) {
                c.taken(s.delivered, now);
            }
            if grid.is_some() {
                st.frames += 1;
            }
        }
        let note = self.timeline_note.get().cloned();
        if let (Some(n), Trigger::TurnEnd, true) = (&note, trigger, grid.is_some()) {
            n(timeline::hub::Note::TurnEnd(id));
        }
        let (Some(key), Some(grid)) = (s.info.key.clone(), grid) else { return };
        self.store.submit(move |db| {
            let stored = timeline::store::store(db, &key, trigger, &grid);
            if let (Ok(st), Some(n)) = (&stored, &note)
                && st.written
            {
                n(timeline::hub::Note::Frame(id, timeline::store::FrameRow { seq: st.seq, at: st.at, trigger, cols: grid.cols(), rows: grid.rows() }));
            }
            log_failure("a timeline frame", stored.map(|_| ()));
        });
    }

    fn resized(self: &Arc<Self>, id: SessionId, now: Instant) {
        let mut st = self.state.lock().unwrap();
        st.schedule.resized(id, now);
        self.arm(st, id);
    }

    fn arm(self: &Arc<Self>, mut st: std::sync::MutexGuard<'_, SaveState>, id: SessionId) {
        let Some(at) = st.deadline(id) else { return };
        if st.stop || st.armed.is_some_and(|armed| armed <= at) {
            return;
        }
        st.armed = Some(at);
        if !st.started {
            let timers = Arc::clone(self);
            if std::thread::Builder::new().name("kaava-saver".into()).spawn(move || timers.run()).is_err() {
                return;
            }
            st.started = true;
        }
        drop(st);
        self.wake.notify_one();
    }

    /// Session `s` exited (`sessions` locked): its final screen is saved at once, if it changed
    /// since its last save.
    fn exited(&self, s: &mut Session, now: Instant) {
        let id = s.info.session_id;
        let due = {
            let st = self.state.lock().unwrap();
            st.on && !st.off.contains(&id) && st.schedule.dirty().contains(&id)
        };
        if due {
            self.save(s, now);
        }
        // Its timeline's last frame.
        self.take_frame(s, Trigger::Exit, now);
        self.removed(id);
    }

    /// Takes session `s`'s screen (`sessions` locked), marks it saved, and hands it to the state
    /// thread.
    fn save(&self, s: &mut Session, now: Instant) {
        // Marked saved whatever comes of it: a session with no engine left (it failed) has no
        // screen to save, and must not stay due.
        let snap = s.save_snapshot();
        {
            let mut st = self.state.lock().unwrap();
            st.schedule.saved(s.info.session_id, now);
            if snap.is_some() {
                st.saves += 1;
            }
        }
        let (Some(key), Some(snap)) = (s.info.key.clone(), snap) else { return };
        self.store.save("a saved screen", move |db| snapshots::store(db, &key, &snap).map(|_| ()));
    }

    fn run(&self) {
        loop {
            let (ids, frames) = {
                let mut st = self.state.lock().unwrap();
                loop {
                    if st.stop {
                        return;
                    }
                    let now = Instant::now();
                    match st.next() {
                        Some(at) if at <= now => break,
                        Some(at) => {
                            st.armed = Some(at);
                            st = self.wake.wait_timeout(st, at - now).unwrap().0;
                        }
                        None => {
                            st.armed = None;
                            self.idle.notify_all();
                            st = self.wake.wait(st).unwrap();
                        }
                    }
                    st.wakeups += 1;
                }
                st.armed = None;
                let now = Instant::now();
                (st.schedule.due(now), st.frames_due(now))
            };
            let Some(sessions) = self.sessions.upgrade() else { return };
            let mut map = sessions.lock().unwrap();
            let now = Instant::now();
            for id in ids {
                match map.get_mut(&id) {
                    Some(s) if s.info.alive => self.save(s, now),
                    // Gone, or ended (its exit saved it): nothing more to save.
                    _ => self.removed(id),
                }
            }
            for (id, trigger) in frames {
                if let Some(s) = map.get_mut(&id).filter(|s| s.info.alive) {
                    self.take_frame(s, trigger, now);
                }
            }
        }
    }

    /// Takes every dirty session's screen at once (`flush`, a stop): under the `sessions` lock,
    /// then waits until the state thread has written them all. Returns how many.
    fn flush(&self, sessions: &Sessions) -> Result<usize> {
        let dirty = {
            let st = self.state.lock().unwrap();
            if !st.on { Vec::new() } else { st.schedule.dirty() }
        };
        let mut map = sessions.lock().unwrap();
        let now = Instant::now();
        let mut n = 0;
        for id in dirty {
            if let Some(s) = map.get_mut(&id) {
                self.save(s, now);
                n += 1;
            }
        }
        drop(map);
        // A flush that left nothing due: the thread, still waiting for the deadline it had, is
        // told now and settles before this returns, so it does not wake for nothing later.
        {
            let mut st = self.state.lock().unwrap();
            if st.armed.is_some() && st.next().is_none() {
                self.wake.notify_one();
                let deadline = Instant::now() + Duration::from_secs(1);
                while st.armed.is_some() && !st.stop && Instant::now() < deadline {
                    st = self.idle.wait_timeout(st, deadline - Instant::now()).unwrap().0;
                }
            }
        }
        // Everything handed over before this is written once it returns.
        self.store.exec(|_| Ok(()))?;
        Ok(n)
    }

    /// Screens saved or not, for every session from now on (the restore mode changed).
    fn set_on(&self, on: bool, ids: impl Iterator<Item = SessionId>) {
        let mut st = self.state.lock().unwrap();
        st.on = on;
        for id in ids {
            let saves = on && !st.off.contains(&id);
            st.schedule.set_saves(id, saves);
        }
    }

    fn stop(&self) {
        self.state.lock().unwrap().stop = true;
        self.wake.notify_one();
    }
}

/// Looks at the signals of the sessions `ids` at `now` (their timer fired).
fn fire_signals(sessions: &Sessions, ids: &[SessionId], now: Instant) {
    let mut map = sessions.lock().unwrap();
    for id in ids {
        if let Some(s) = map.get_mut(id) {
            if s.signals_armed.is_some_and(|at| at <= now) {
                s.signals_armed = None;
            }
            s.pump_signals(now);
        }
    }
}

/// The connections that watch signals ([`SessionManager::watch_signals`]): each is sent every
/// session's signals, a spinner's turn only for the session it shows ([`Teller`]). One that has
/// finished is dropped at the next message.
#[derive(Default)]
pub struct Watchers {
    list: Mutex<Vec<Watcher>>,
}

enum Watcher {
    /// A connection: it shows the session its `focus` names.
    Backlog(Arc<Backlog>, Teller),
    /// Tests: every settled message, as the session's settler makes them (no [`Teller`]).
    Channel(UnboundedSender<kaava_ipc::ServerMsg>),
    /// Tests: as a connection that shows the session in the cell.
    Client(UnboundedSender<kaava_ipc::ServerMsg>, Arc<Mutex<Option<SessionId>>>, Teller),
}

impl Watchers {
    /// Session `id` settled `msg` at `now` (or nothing: a check came due, or a client may show it
    /// now). Sends each watcher what it is to be told of it now, and gives when a spinner turn
    /// held back for one that shows it comes due.
    fn send(&self, id: SessionId, msg: Option<&Message>, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut tell = |teller: &mut Teller, shown: bool, sink: &mut dyn FnMut(kaava_ipc::ServerMsg) -> bool| {
            let (m, due) = teller.step(id, msg, shown, now);
            next = match (next, due) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            m.is_none_or(|m| sink(signals_msg(id, &m.facts, m.bell)))
        };
        self.list.lock().unwrap().retain_mut(|w| match w {
            Watcher::Backlog(b, teller) => tell(teller, b.focus() == Some(id), &mut |m| b.send(m)),
            Watcher::Channel(tx) => msg.is_none_or(|m| tx.send(signals_msg(id, &m.facts, m.bell)).is_ok()),
            Watcher::Client(tx, focus, teller) => {
                let shown = *focus.lock().unwrap() == Some(id);
                tell(teller, shown, &mut |m| tx.send(m).is_ok())
            }
        });
        next
    }

    fn add(&self, w: Watcher) {
        self.list.lock().unwrap().push(w);
    }

    /// Session `id` is gone: nothing more is kept of it.
    fn forget(&self, id: SessionId) {
        for w in self.list.lock().unwrap().iter_mut() {
            if let Watcher::Backlog(_, teller) | Watcher::Client(_, _, teller) = w {
                teller.forget(id);
            }
        }
    }
}

/// A `signals` message for session `id`.
fn signals_msg(id: SessionId, facts: &Facts, bell: bool) -> kaava_ipc::ServerMsg {
    kaava_ipc::ServerMsg::Signals {
        session_id: id,
        title: facts.title.clone(),
        cursor_hidden: facts.cursor_hidden,
        progress: facts.progress.map(|(state, value)| kaava_ipc::Progress { state, value }),
        agent: facts.agent.clone(),
        bell,
    }
}

/// How long before it was first seen an agent typed in a shell may have started, when its process can't
/// say (its session's start, which the linker matches against).
pub const TYPED_SLACK: Duration = Duration::from_secs(20);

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
    /// The session's screen as of the same point: the snapshot a client attaching draws, at its
    /// size (`None` if the session's engine has failed).
    pub screen: Option<Screen>,
    /// Live events after the snapshot. Ends (`recv()` returns `None`) after `Exited`; for a session
    /// that had already exited when attached (`info.alive == false`), it ends at once.
    pub events: UnboundedReceiver<Event>,
    pub subscriber: u64,
}

/// A snapshot of a session's screen ([`Engine::snapshot`]) and the size it was taken at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub bytes: Vec<u8>,
    pub cols: u16,
    pub rows: u16,
}

impl Attachment {
    /// The raw scrollback as it was when the live stream began (what a client attaching got
    /// before the snapshots; see [`Self::screen`] for what it gets now).
    pub fn snapshot(&self) -> &[u8] {
        &self.replay_frame[FRAME_HEADER..]
    }
}

enum Subscriber {
    Channel(UnboundedSender<Event>),
    /// A client connection's lane.
    Backlog(Arc<Backlog>, Arc<Lane>),
    /// A client connection's attachment to a session it does not show ([`Hidden`]).
    Hidden(Arc<Hidden>),
}

impl Subscriber {
    /// Whether output it gets is parsed by a client, which then answers the queries in it. A held
    /// hidden attachment gets none: queries in output only it sees are the supervisor's to answer.
    fn is_live(&self) -> bool {
        match self {
            Subscriber::Hidden(h) => h.is_streaming(),
            _ => true,
        }
    }
}

/// A client's attachment to a session it does not show (a hidden tab: [`SessionManager::pause`]).
/// It streams like any attachment while the session's output is light, and is held while it is
/// heavy (see the module docs); the session switches it, under the `sessions` lock.
pub struct Hidden {
    key: u64,
    session: SessionId,
    backlog: Arc<Backlog>,
    state: Mutex<HiddenState>,
}

struct HiddenState {
    /// Streaming: the lane its output goes to. `None`: held.
    lane: Option<Arc<Lane>>,
    /// Held: the stream offset the client's terminal is at, if known (else a snapshot).
    position: Option<u64>,
    /// `Activity` has been sent (once per pause).
    told: bool,
}

impl HiddenState {
    /// Holds it: its lane (if any) is closed, and the client's position is where the writer
    /// left it. Returns the replies owed for what the lane dropped unwritten.
    fn hold(&mut self, backlog: &Backlog) -> Vec<u8> {
        let Some(lane) = self.lane.take() else { return Vec::new() };
        backlog.close(&lane);
        self.position = lane.position();
        lane.take_unanswered()
    }
}

impl Hidden {
    fn new(session: SessionId, backlog: &Arc<Backlog>, lane: Option<Arc<Lane>>) -> Arc<Self> {
        let state = HiddenState { lane, position: None, told: false };
        Arc::new(Self { key: next_key(), session, backlog: Arc::clone(backlog), state: Mutex::new(state) })
    }

    /// Whether its session's output streams to the client (else it is held).
    pub fn is_streaming(&self) -> bool {
        self.state.lock().unwrap().lane.is_some()
    }

    /// The session's event: into the lane while streaming; while held, `Activity` at the first
    /// output and `Exited` at the end. A lane that takes no more (overrun, or the connection is
    /// gone) is held from here, and what it dropped is owed. False once the connection is gone.
    fn notice(&self, ev: &Event, owed: &mut Vec<u8>) -> bool {
        let mut st = self.state.lock().unwrap();
        if matches!(ev, Event::Output(..)) && !st.told {
            st.told = true;
            if !self.backlog.send(kaava_ipc::ServerMsg::Activity { session_id: self.session }) {
                return false;
            }
        }
        if let Some(lane) = &st.lane {
            if self.backlog.push(lane, ev) {
                return true;
            }
            owed.extend(st.hold(&self.backlog));
        }
        match ev {
            Event::Exited(session_id, exit_code, killed) => {
                self.backlog.send(kaava_ipc::ServerMsg::Exited { session_id: *session_id, exit_code: *exit_code, killed: *killed })
            }
            _ => !self.backlog.is_finished(),
        }
    }
}

/// What [`Session::deliver`] found at a point of a chunk.
enum Mark {
    /// The reply to a query, known when it was found (kitty's).
    Reply(Vec<u8>),
    /// A query whose reply is read from the terminal state at its point.
    Ask(Query),
    /// A change of the modes kept beside the engine, or of win32-input-mode.
    Track(VtEvent),
    /// The kitty flags are now these: the chunk is split here.
    Kitty(u8),
    /// The shell's prompt hook spoke.
    Shell(vt::ShellMark),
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
    /// It runs (or ran) a shell profile's command (`kaava_ipc::shell`), not PowerShell: a restored
    /// one is never continued (`reopen` would start PowerShell under its screen).
    ran_command: bool,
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
    /// The start of a character the last read ended inside of, held for the next read (see the
    /// module docs): at most 3 bytes.
    utf8_carry: Vec<u8>,
    /// Every output byte delivered (recorded and broadcast): the stream offset of the next one.
    delivered: u64,
    /// Reads the delivered output (see the module docs).
    vt: Scanner,
    /// A shell's commands and what each printed (Kaava Remote).
    commands: crate::shell_cmds::Commands,
    /// What xterm.js's DECRQM reports that the engine does not keep (`vt::XtermModes`).
    modes: XtermModes,
    kitty: KittyFlags,
    /// The kitty flags as of the end of the delivered output (`kitty` runs ahead of it while a
    /// chunk is split at its changes).
    flags: u8,
    /// Replies owed to queries that reached no client, while there is no writer yet to send them.
    owed: Vec<u8>,
    /// Every reply byte the supervisor has answered the program with.
    answered: u64,
    /// When the oldest output not delivered yet came from the reader (held by the coalescer, or
    /// an incomplete character): what a query in it has waited in the supervisor since.
    undelivered_since: Option<Instant>,
    /// The replies the supervisor sent as their output was delivered (no client streamed it), and
    /// the longest any of them had waited in the supervisor ([`SessionManager::reply_waits`]).
    reply_waits: (u64, Duration),
    /// When hidden attachments stream (see the module docs).
    policy: HiddenPolicy,
    meter: Meter,
    started: Instant,
    /// Its terminal state (see the module docs); `None` once it has failed.
    engine: Option<Engine>,
    /// The engine panics at its next call: `KAAVA_ENGINE_FAIL=1` in a debug build (hands-on check
    /// 37 of docs/plans/2026-11-23-headless-vt.md), and tests.
    engine_fails: bool,
    /// What the output says about the session, settled (see the module docs).
    settler: Settler,
    /// Where its signals go, and the timer that settles them (`None`: nowhere, no timer; a session
    /// made by tests).
    watchers: Option<Arc<Watchers>>,
    signal_timers: Option<Arc<SignalTimers>>,
    /// The earliest signals check armed.
    signals_armed: Option<Instant>,
    /// When a spinner turn held back for a watcher that shows this session comes due.
    signals_held: Option<Instant>,
    /// Where its state row is kept (`None`: nowhere; a manager without a state database).
    store: Option<Arc<Store>>,
    /// Saves its screen (`None`: never; no state database).
    saver: Option<Arc<SaveTimers>>,
    /// A restored session's size, as it was saved.
    restored_size: (u16, u16),
    /// A restored session's saved screen, opened for the attach under way (taken by its lane):
    /// the frame and its size.
    restored_frame: Option<(Vec<u8>, u16, u16)>,
    /// The saved screen has been looked up for the attach under way (`restored_frame` is what was
    /// found, if anything): the attach needs no state-thread work. Cleared by the lane that takes it.
    restored_ready: bool,
    /// A Claude tab's link (Task 10): told when its process ends.
    links: Option<Arc<LinkHub>>,
    /// A Claude tab's process id (Resume's live check tells Kaava's own writers by it); a shell
    /// tab's while it follows a Claude started in it.
    child_pid: Option<u32>,
    /// A shell tab's watch for a Claude started in it (`shell_claude`): told when it ends.
    shells: Option<Arc<claude_agent::shell_claude::ShellClaudes>>,
    /// Its peeks' timers, only while a client peeks it ([`SessionManager::peek_start`]): with none,
    /// its output costs Peek nothing.
    peek: Option<Arc<PeekTimers>>,
    /// Kaava Remote's views, only while a phone views it.
    view: Option<Arc<ViewTimers>>,
    /// Its console's size now, and the phone that holds it.
    size: (u16, u16),
    hold: Option<Hold>,
    /// What the user has typed into its prompt and not sent (the composer's checks: compose.rs).
    draft: Draft,
    /// Its settled state has been Idle at least once (its agent at its prompt): before that, a
    /// dialog is part of its start (the composer's `prompt_seen`).
    prompt_seen: bool,
    /// The phase this tab's agent, if it is not Claude, was last in (started as its tab, or typed in a
    /// shell): a turn's end is read from it.
    agent_phase: Option<timeline::capture::Phase>,
    /// The phase of whatever agent is in it, as its result card's hub was last told.
    turn_phase: Option<timeline::capture::Phase>,
    /// A plain shell tab's hub and each such agent's folder (its environment's), for one typed at its
    /// prompt: followed while it reports itself in it ([`kaava_ipc::AgentReport`]), or is seen in it.
    shell_hub: Option<std::sync::Weak<LinkHub>>,
    typed_homes: Vec<(&'static dyn crate::agents::Adapter, std::path::PathBuf)>,
    /// The agent in this shell tab now (and the hub was told).
    typed: Option<&'static dyn crate::agents::Adapter>,
    /// An agent that does not report itself, its process found in this shell tab: reported for it
    /// ([`kaava_ipc::AGENT_SEEN`]) until it exits.
    seen: Option<&'static dyn crate::agents::Adapter>,
    /// Its title may be such an agent's: its process is being looked for, or waited on.
    looking: bool,
    /// A plain shell tab's own process and its creation time.
    shell_process: Option<(u32, u64)>,
    /// A composer message waiting to be typed into it (MC3: one at most).
    held: Option<Held>,
    /// The redactor's hold on the keys its launch profile gave it (the adapters plan, AP11):
    /// released once its last screen and frame are sealed.
    redact: Option<u64>,
    /// Kaava is ending it (a Kill, a close, the supervisor's stop: where the trigger feed is told):
    /// its `Exited` says so.
    killed: bool,
}

/// A composer message waiting in the supervisor for its recipient (the controller plan's MC3): its
/// id, the bytes to type, how it may be typed, where its receipts go, and why it waits.
struct Held {
    id: String,
    bytes: Vec<u8>,
    /// Its text's hash, for its transcript receipts (M1.2).
    hash: u64,
    rule: Rule,
    sink: Arc<Backlog>,
    reason: kaava_ipc::ReceiptReason,
    /// It has waited on Claude Code's folder trust dialog: if Claude exits before it links (the
    /// folder not trusted), it is cancelled, saying so.
    trust_seen: bool,
}

/// Tests: what runs between a composer check and its write (C1's race test).
#[cfg(test)]
type BetweenHook = Box<dyn Fn(&Sessions) + Send>;

/// Sends message `id`'s receipt for session `session` to `sink`.
fn receipt(sink: &Backlog, id: &str, session: SessionId, state: kaava_ipc::ReceiptState, reason: Option<kaava_ipc::ReceiptReason>) {
    sink.send(kaava_ipc::ServerMsg::Receipt { id: id.to_owned(), session_id: session, state, reason });
}

/// Debug builds: `KAAVA_ENGINE_FAIL=1` makes every session's engine fail at its first use, to see
/// the fallback by hand.
fn engine_fail_requested() -> bool {
    cfg!(debug_assertions) && std::env::var_os("KAAVA_ENGINE_FAIL").is_some_and(|v| v == "1")
}

impl Session {
    /// A session whose terminal is `cols` x `rows` and whose raw scrollback keeps `raw_cap` bytes.
    fn new(info: SessionInfo, cols: u16, rows: u16, raw_cap: usize) -> Self {
        Self {
            info,
            scrollback: Scrollback::new(raw_cap),
            subscribers: HashMap::new(),
            pty: Pty::Starting { kill_requested: false },
            input: None,
            out: Coalescer::new(COALESCE_WINDOW, COALESCE_MAX),
            produced: 0,
            utf8_carry: Vec::new(),
            delivered: 0,
            vt: Scanner::with_c1(),
            commands: Default::default(),
            modes: XtermModes::default(),
            kitty: KittyFlags::default(),
            flags: 0,
            owed: Vec::new(),
            answered: 0,
            undelivered_since: None,
            reply_waits: (0, Duration::ZERO),
            policy: HiddenPolicy::default(),
            meter: Meter::default(),
            started: Instant::now(),
            engine: Some(Engine::new(cols, rows)),
            engine_fails: engine_fail_requested(),
            settler: Settler::default(),
            watchers: None,
            signal_timers: None,
            signals_armed: None,
            signals_held: None,
            store: None,
            saver: None,
            restored_size: (cols, rows),
            restored_frame: None,
            restored_ready: false,
            links: None,
            child_pid: None,
            shells: None,
            peek: None,
            view: None,
            size: (cols, rows),
            hold: None,
            draft: Draft::default(),
            prompt_seen: false,
            agent_phase: None,
            turn_phase: None,
            shell_hub: None,
            typed_homes: Vec::new(),
            typed: None,
            seen: None,
            looking: false,
            shell_process: None,
            held: None,
            redact: None,
            killed: false,
            ran_command: false,
        }
    }

    /// Its screen as the saver keeps it, taken under the `sessions` lock (`None`: no engine).
    fn save_snapshot(&mut self) -> Option<snapshots::Snapshot> {
        let (offset, kitty) = (self.delivered, self.flags);
        self.with_engine("save", |e| {
            e.settle();
            let mut stream = Vec::with_capacity(64 * 1024);
            e.snapshot(&mut stream);
            let term = e.term();
            snapshots::Snapshot {
                stream,
                cols: term.columns() as u16,
                rows: term.screen_lines() as u16,
                stream_offset: offset,
                kitty_flags: kitty,
                alt_screen: term.mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN),
                width_table: crate::engine::width::TABLE_VERSION,
            }
        })
    }

    /// A session restored from the state database: it ended in an earlier run (or in this one,
    /// and was kept for its tab). No process, no engine: nothing more comes from it.
    fn restored(info: SessionInfo, cols: u16, rows: u16) -> Self {
        let mut s = Self::new(info, cols.clamp(1, MAX_COLS), rows.clamp(1, MAX_ROWS), 1);
        s.pty = Pty::Released;
        s.engine = None;
        s
    }

    /// The scanner's signals after a delivered chunk: settled, sent when due.
    fn observe_signals(&mut self, now: Instant) {
        let said = self.vt.signals();
        match self.seen.filter(|_| said.agent.is_none()) {
            Some(a) => {
                let mut said = said.clone();
                said.agent = Some(crate::agents::seen_report(a, said.title.as_deref()));
                self.settler.observe(&said, now);
            }
            None => self.settler.observe(said, now),
        }
        self.pump_signals(now);
    }

    /// A plain shell's settled `title` may be an agent's that does not report itself: its process is looked
    /// for under the shell, off this thread, and if it is there, it is this tab's until it exits.
    fn look_for_agent(&mut self, title: Option<&str>) {
        if self.looking || self.typed.is_some() {
            return;
        }
        let (Some(title), Some(shell), Some(hub)) = (title, self.shell_process, self.shell_hub.clone()) else { return };
        let Some(&(agent, _)) = self.typed_homes.iter().find(|(a, _)| a.titled(title)) else { return };
        let id = self.info.session_id;
        self.looking = std::thread::Builder::new()
            .name("agent-seen".into())
            .spawn(move || {
                let found = agent.running(shell);
                let tell = |seen: Option<&'static dyn crate::agents::Adapter>, looking: bool| {
                    let Some(map) = hub.upgrade().and_then(|h| h.sessions.upgrade()) else { return };
                    if let Some(s) = map.lock().unwrap().get_mut(&id) {
                        (s.seen, s.looking) = (seen, looking);
                        s.observe_signals(Instant::now());
                    }
                };
                if let Some(running) = found {
                    tell(Some(agent), true);
                    running.wait();
                }
                tell(None, false);
            })
            .is_ok();
    }

    /// Sends the session's signals if a message is due at `now`, and arms the timer for the next
    /// check, if any (none while nothing is pending).
    fn pump_signals(&mut self, now: Instant) {
        self.pump_signals_for(now, false);
    }

    /// As [`Self::pump_signals`]; `shown`: a watcher may show this session now, so a spinner turn
    /// held back for it is due if it has waited [`crate::signals::SPINNER_GAP`].
    fn pump_signals_for(&mut self, now: Instant, shown: bool) {
        if !self.info.alive {
            return;
        }
        let (msg, next) = self.settler.poll(now);
        if let Some(m) = &msg
            && crate::agents::phase_of(&self.info, &m.facts) == Some(timeline::capture::Phase::Idle)
        {
            self.prompt_seen = true;
        }
        if let (Some(m), Some(saver)) = (&msg, self.saver.clone()) {
            saver.phase(self, &m.facts, now);
        }
        // An agent typed in a plain shell: followed from its first report, let go at its last.
        if let Some(m) = &msg
            && self.info.program == Program::Shell
            && self.info.agent.is_none()
        {
            let now_in = crate::agents::reported(&self.info, &m.facts);
            if now_in.map(|a| a.id()) != self.typed.map(|a| a.id()) {
                self.typed = now_in;
                if let Some(hub) = self.shell_hub.as_ref().and_then(std::sync::Weak::upgrade) {
                    let home = now_in.and_then(|a| self.typed_homes.iter().find(|(b, _)| b.id() == a.id())).cloned();
                    let (id, cwd) = (self.info.session_id, self.info.cwd.clone());
                    // Off `sessions`: following takes the hub's shell gate, then `sessions`.
                    let _ = std::thread::Builder::new().name("agent-shell".into()).spawn(move || {
                        // One straight after another: the first is let go.
                        hub.release_typed(id, now_in);
                        if let Some((agent, home)) = home {
                            hub.adopt_typed(id, agent, &home, cwd);
                        }
                    });
                }
            }
            self.look_for_agent(m.facts.title.as_deref());
        }
        // Such an agent's phase: its calls are read while it works; at Codex's turn's end its limits may have
        // moved (the usage thread reads them).
        let hub = self.links.clone().or_else(|| self.shell_hub.as_ref().and_then(std::sync::Weak::upgrade));
        if let (Some(m), Some(h)) = (&msg, &hub)
            && let Some(agent) = crate::agents::for_session(&self.info).or_else(|| crate::agents::reported(&self.info, &m.facts)).filter(|a| a.program() == Program::Shell)
        {
            use timeline::capture::Phase;
            let phase = crate::agents::phase_of(&self.info, &m.facts);
            if phase != self.agent_phase {
                h.calls.phase(self.info.session_id, matches!(phase, Some(Phase::Working | Phase::NeedsYou)));
            }
            if phase == Some(Phase::Idle)
                && matches!(self.agent_phase, Some(Phase::Working | Phase::NeedsYou))
                && agent.caps().usage == crate::agents::UsageKind::CodexLimits
                && let (Some(u), Some(home)) = (h.usage.get(), self.typed_homes.iter().find(|(a, _)| a.id() == agent.id()).map(|(_, h)| h.clone()).or_else(|| agent.home(None)))
            {
                u.codex_turn(home);
            }
            self.agent_phase = phase;
        }
        // Its own turn's result card: read at the turn's end.
        if let (Some(m), Some(h)) = (&msg, &hub) {
            let phase = self.agent_by(&m.facts, Some(h)).and_then(|a| a.phase(&m.facts));
            if phase != self.turn_phase {
                h.cards.phase(self.info.session_id, phase, claude_agent::clock::now_ms());
                self.turn_phase = phase;
            }
        }
        // The playbook runner (the controller plan, M2.2): only while a run is active.
        if let (Some(m), Some(h)) = (&msg, &self.links)
            && h.runs.active()
        {
            h.runs.phase(self.info.session_id, crate::agents::phase_of(&self.info, &m.facts));
        }
        // The trigger feed (the phone companion plan, Task 3) and the phones' tabs.
        if msg.is_some() {
            self.tell_state();
        }
        if let Some(w) = &self.watchers
            && (msg.is_some() || shown || self.signals_held.is_some_and(|at| at <= now))
        {
            self.signals_held = w.send(self.info.session_id, msg.as_ref(), now);
        }
        // A held message is checked again whenever the settled state may have changed (MC3), after
        // the watchers are told of it (a client sees the Idle, then the message sent).
        self.retry_held(now);
        // The receipts' Started (M1.2): the settled title, spinning or not.
        if let Some(h) = &self.links {
            h.receipts.phase(self.info.session_id, self.spinning());
        }
        let next = match (next, self.signals_held) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if let Some(next) = next {
            self.arm_signals(next);
        }
    }

    /// A signals check (and so a held message's) at `at`, unless one is armed sooner.
    fn arm_signals(&mut self, at: Instant) {
        if let Some(timers) = &self.signal_timers
            && self.signals_armed.is_none_or(|armed| at < armed)
            && timers.arm(at, self.info.session_id)
        {
            self.signals_armed = Some(at);
        }
    }

    /// A message held because the user pressed a key in the tab is checked again when that
    /// window ends: the key may change nothing on the screen after it (Enter on Claude Code's
    /// trust dialog, then its prompt drawn within the window), so no settled change would.
    fn arm_held_typing(&mut self, now: Instant) {
        if self.held.as_ref().is_some_and(|h| h.reason == kaava_ipc::ReceiptReason::Typing)
            && let Some(at) = self.draft.typing_until().filter(|&at| at > now)
        {
            self.arm_signals(at);
        }
    }

    // ---- The composer (the controller plan, M1.1; compose.rs) ----

    /// What the composer's checks read of it at `now` (`sessions` locked). Its engine is settled
    /// first (lines held back unparsed are parsed), so its modes are read as of all its output.
    fn recipient(&mut self, now: Instant) -> Recipient {
        let id = self.info.session_id;
        // Claude Code's folder trust dialog, read off its screen (only a Claude tab's).
        let claude = self.info.program == Program::Claude;
        let screen = self.with_engine("compose", |e| {
            e.settle();
            (e.mode().contains(alacritty_terminal::term::TermMode::BRACKETED_PASTE), claude && crate::agents::claude::trust::shown(e.term()))
        });
        let (bracketed_paste, trust_dialog) = (screen.map(|s| s.0), screen.is_some_and(|s| s.1));
        let (facts, settling) = self.settler.settled();
        Recipient {
            program: self.info.program,
            ended: !self.info.alive,
            running: self.info.alive && self.input.is_some(),
            // Lock order: `sessions`, then the hub's `links` (nothing takes them the other way).
            link: self.links.as_ref().and_then(|h| h.links.lock().unwrap().get(&id).map(|l| l.state)),
            bracketed_paste,
            phase: crate::agents::phase_of(&self.info, facts),
            settling,
            draft: self.draft.dirty(),
            typing: self.draft.typing(now),
            on_hold: self.info.held == Some(true),
            trust_dialog,
            prompt_seen: self.prompt_seen,
        }
    }

    /// Message `id` (its text's hash `hash`) was just typed into it, `sessions` locked: its `sent`
    /// receipt to `sink`, and its transcript receipts awaited (M1.2).
    fn sent(&self, id: &str, hash: u64, sink: &Arc<Backlog>) {
        let session = self.info.session_id;
        receipt(sink, id, session, kaava_ipc::ReceiptState::Sent, None);
        if let Some(h) = &self.links {
            h.receipts.sent(id, session, hash, self.spinning(), sink);
        }
    }

    /// Whether its settled title is a spinner (Claude working), by its agent's rule.
    fn spinning(&self) -> bool {
        let facts = crate::signals::Facts { title: self.settler.settled().0.title.clone(), cursor_hidden: false, progress: None, agent: None };
        crate::agents::phase_of(&self.info, &facts) == Some(timeline::capture::Phase::Working)
    }

    /// Types `bytes` (Kaava's own write: never the user's draft) for its writer thread, `sessions`
    /// locked. False if it takes no input (it is starting or has ended). A paste then Enter counts
    /// as a prompt sent for its timeline, as one the user typed does.
    fn type_now(&mut self, bytes: &[u8], now: Instant) -> bool {
        let Some(input) = &self.input else { return false };
        if input.send(bytes.to_vec()).is_err() {
            return false;
        }
        if let Some(saver) = &self.saver {
            saver.input(self.info.session_id, bytes, now);
        }
        true
    }

    /// Checks its held message again (`sessions` locked): typed if it passes now, kept (its receipt
    /// sent again only when the reason it waits changes), or skipped for good. Dropped without a
    /// word if the connection it came from has gone: nobody would see it typed.
    fn retry_held(&mut self, now: Instant) {
        let Some(h) = &self.held else { return };
        let (session, rule) = (self.info.session_id, h.rule);
        if h.sink.is_finished() {
            self.held = None;
            return;
        }
        match compose::check(&self.recipient(now), rule) {
            Verdict::Hold(reason) => {
                if let Some(h) = self.held.as_mut().filter(|h| h.reason != reason) {
                    h.reason = reason;
                    h.trust_seen |= reason == kaava_ipc::ReceiptReason::TrustFolder;
                    receipt(&h.sink, &h.id, session, kaava_ipc::ReceiptState::Held, Some(reason));
                }
                self.arm_held_typing(now);
            }
            Verdict::Type => {
                let h = self.held.take().expect("held");
                if self.type_now(&h.bytes, now) {
                    self.sent(&h.id, h.hash, &h.sink);
                } else {
                    receipt(&h.sink, &h.id, session, kaava_ipc::ReceiptState::Skipped, Some(kaava_ipc::ReceiptReason::Ended));
                }
            }
            Verdict::Skip(reason) => {
                let h = self.held.take().expect("held");
                receipt(&h.sink, &h.id, session, kaava_ipc::ReceiptState::Skipped, Some(reason));
            }
        }
    }

    /// Runs `f` on the engine, if the session still has one. A panic is contained: the engine is
    /// dropped and the session carries on without it (see the module docs), logged once (its
    /// panic message is printed by the panic hook just before).
    fn with_engine<R>(&mut self, what: &str, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
        let engine = self.engine.as_mut()?;
        let fails = std::mem::take(&mut self.engine_fails);
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if fails {
                panic!("the engine was made to fail (KAAVA_ENGINE_FAIL)");
            }
            f(engine)
        }));
        match ran {
            Ok(r) => Some(r),
            Err(_) => {
                self.engine = None;
                eprintln!(
                    "session {}: its terminal engine failed ({what}); it carries on without one, replayed from the last {} KiB of its output",
                    self.info.session_id,
                    self.scrollback_cap() / 1024
                );
                None
            }
        }
    }

    fn scrollback_cap(&self) -> usize {
        self.scrollback.cap()
    }

    /// Resizes the terminal state after the output held so far, which the client's terminal
    /// parsed at the old size (it resizes before it sends the resize).
    fn resize_engine(&mut self, cols: u16, rows: u16, now: Instant) {
        self.flush(now);
        self.with_engine("resize", |e| e.resize(cols, rows));
        self.commands.resized(cols, rows);
        self.view_moved(now);
        if let Some(saver) = &self.saver {
            saver.resized(self.info.session_id, now);
        }
    }

    /// Whether its hidden attachments are held now: it went over the rate less than the hold-off
    /// ago, and is past its startup grace.
    fn heavy(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) >= self.policy.grace
            && self.meter.over_at.is_some_and(|t| now.saturating_duration_since(t) < self.policy.hold_off)
    }

    /// Holds or streams each hidden attachment as the session's output now calls for, before the
    /// next chunk is recorded: a held one streams again with what it missed, the chunk follows.
    fn steer_hidden(&mut self, now: Instant) {
        if !self.subscribers.values().any(|s| matches!(s, Subscriber::Hidden(_))) {
            return;
        }
        let heavy = self.heavy(now);
        let hidden: Vec<Arc<Hidden>> =
            self.subscribers.values().filter_map(|s| if let Subscriber::Hidden(h) = s { Some(Arc::clone(h)) } else { None }).collect();
        let mut owed = Vec::new();
        for h in hidden {
            let mut st = h.state.lock().unwrap();
            match &st.lane {
                Some(lane) if heavy || lane.is_stale() => owed.extend(st.hold(&h.backlog)),
                None if !heavy && !h.backlog.is_finished() => {
                    let lane = self.open_lane(&h.backlog, st.position);
                    lane.set_lingers(true);
                    st.lane = Some(lane);
                }
                _ => {}
            }
        }
        self.answer(&owed);
    }

    /// A new lane of this session in `backlog` (not subscribed): `Attached`, then a catch-up from
    /// stream offset `from` if that is possible and small enough (see [`SessionManager::resume`]:
    /// the session is alive, the raw scrollback still holds everything since `from`, and that is
    /// at most [`CATCH_UP_MAX`]), else a snapshot of the session's screen, at its size (the raw
    /// scrollback, with no size, if the session has no engine); `Exited` after it for a session
    /// that has ended.
    fn open_lane(&mut self, backlog: &Arc<Backlog>, from: Option<u64>) -> Arc<Lane> {
        let lane = Lane::new(next_key(), self.info.session_id);
        let end = self.delivered;
        let ring_start = end.saturating_sub(self.scrollback.len() as u64);
        match from {
            Some(from) if self.info.alive && from >= ring_start && from <= end && end - from <= CATCH_UP_MAX => {
                let mut frame = Vec::with_capacity(FRAME_HEADER + (end - from) as usize);
                frame.extend_from_slice(&self.info.session_id.to_le_bytes());
                self.scrollback.append_from((from - ring_start) as usize, &mut frame);
                backlog.open_at(&lane, self.info.clone(), self.flags, frame, end, Some(from), None);
            }
            _ => {
                // A restored session: its saved screen (Task 8), opened for this attach only (the
                // next one looks it up again).
                let restored = self.restored_frame.take();
                self.restored_ready = false;
                match restored.or_else(|| self.screen_frame()) {
                    Some((frame, cols, rows)) => backlog.open_at(&lane, self.info.clone(), self.flags, frame, end, None, Some((cols, rows))),
                    // Only after the engine failed: the raw scrollback, as before it existed.
                    None => backlog.open_at(&lane, self.info.clone(), self.flags, self.replay_frame(), end, None, None),
                }
            }
        }
        lane
    }

    /// The session's screen as an output frame (the session id, then [`Engine::snapshot`]: a VT
    /// stream that rebuilds screen, history and modes in a terminal just reset), and the size it
    /// was taken at. `None` if the session has no engine (it failed, now or before).
    fn screen_frame(&mut self) -> Option<(Vec<u8>, u16, u16)> {
        let id = self.info.session_id;
        self.with_engine("snapshot", |e| {
            let mut frame = Vec::with_capacity(FRAME_HEADER + 64 * 1024);
            frame.extend_from_slice(&id.to_le_bytes());
            e.settle();
            e.snapshot(&mut frame);
            let term = e.term();
            (frame, term.columns() as u16, term.screen_lines() as u16)
        })
    }

    /// The raw scrollback as an output frame, copied once.
    fn replay_frame(&self) -> Vec<u8> {
        let mut frame = Vec::with_capacity(FRAME_HEADER + self.scrollback.len());
        frame.extend_from_slice(&self.info.session_id.to_le_bytes());
        self.scrollback.append_to(&mut frame);
        frame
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
        self.answered += replies.len() as u64;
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
    fn deliver(&mut self, chunk: Chunk, now: Instant) {
        // Most output: no sequence in it, nor half of one (an ESC, or a C1 control's lead byte),
        // and no bell, so nothing to look at.
        if self.vt.is_idle() && memchr::memchr3(0x1b, 0xc2, 0x07, &chunk).is_none() {
            self.send(chunk, Vec::new(), now);
            return;
        }
        let mut marks = Vec::new();
        let (scanner, kitty) = (&mut self.vt, &mut self.kitty);
        scanner.scan(&chunk, |at, ev| match ev {
            // Kitty's flags are known here; every other reply is read from the terminal state at
            // its point in the stream, as `send` feeds the engine.
            VtEvent::Query(Query::KittyFlags) => marks.push((at, Mark::Reply(vt::reply(Query::KittyFlags, kitty.current(), None)))),
            VtEvent::Query(q) => marks.push((at, Mark::Ask(q))),
            VtEvent::PrivateMode(..) | VtEvent::SoftReset | VtEvent::Win32Input(_) => marks.push((at, Mark::Track(ev))),
            ev => {
                if ev == VtEvent::HardReset {
                    marks.push((at, Mark::Track(ev)));
                }
                if kitty.apply(ev) {
                    marks.push((at, Mark::Kitty(kitty.current())));
                }
            }
        });
        // No client's terminal knows this one: always answered here, and before those it is asked with.
        if self.vt.take_status_asked() {
            self.answer(vt::STATUS_REPLY);
        }
        let said = self.vt.take_shell_marks();
        if !said.is_empty() && self.info.program == Program::Shell {
            marks.extend(said.into_iter().map(|(at, m)| (at, Mark::Shell(m))));
            marks.sort_by_key(|(at, _)| *at);
        }
        self.observe_signals(now);
        // Remote Control's link (the phone companion plan, CP13): only a Claude tab's.
        if let Some(url) = self.vt.take_remote_link()
            && self.info.program == Program::Claude
            && let Some(h) = &self.links
        {
            h.remote_seen(self.info.session_id, self.info.key.as_deref(), &url);
        }
        if !marks.iter().any(|(_, m)| matches!(m, Mark::Kitty(_))) {
            self.send(chunk, marks, now);
            return;
        }
        // Split after each change, so that it reaches subscribers exactly where it happened.
        let id = self.info.session_id;
        let (mut start, mut piece) = (0, Vec::new());
        for (at, mark) in marks {
            match mark {
                Mark::Kitty(flags) => {
                    self.send(Chunk::new(id, &chunk[start..at]), std::mem::take(&mut piece), now);
                    self.flags = flags;
                    self.broadcast(Event::Kitty(id, flags));
                    start = at;
                }
                mark => piece.push((at - start, mark)),
            }
        }
        if start < chunk.len() {
            self.send(Chunk::new(id, &chunk[start..]), piece, now);
        }
    }

    /// Records `chunk` and broadcasts it with the replies to its queries (`marks`, at their
    /// offsets in it), which the supervisor sends the program itself if no live client received
    /// it. Hidden attachments are held or streamed first, as the session's output rate now calls
    /// for. The engine is fed the chunk here, in pieces only where a reply is read from it: up to
    /// each query, whose reply is then that of a terminal at that point (a query's last byte ends
    /// a sequence, which ends any print run too, so the pieces leave the engine as one feed would).
    fn send(&mut self, mut chunk: Chunk, marks: Vec<(usize, Mark)>, now: Instant) {
        self.meter.note(&self.policy, chunk.len(), now);
        self.steer_hidden(now);
        let mut replies = Vec::new();
        let mut fed = 0;
        // Up to here, a running command has its output.
        let mut told = 0;
        for (at, mark) in marks {
            match mark {
                Mark::Reply(r) => replies.extend(r),
                Mark::Ask(q) => {
                    if matches!(q, Query::CursorPosition { .. } | Query::Mode { .. }) {
                        self.with_engine("feed", |e| e.feed(&chunk[fed..at]));
                        fed = at;
                    }
                    let screen = self.engine.as_ref().map(|engine| vt::Screen { engine, modes: &self.modes });
                    replies.extend(vt::reply(q, self.kitty.current(), screen));
                }
                Mark::Track(VtEvent::Win32Input(on)) => {
                    self.with_engine("set_win32", |e| e.set_win32(on));
                }
                Mark::Track(ev) => self.modes.apply(ev),
                Mark::Shell(m) => {
                    self.commands.output(&chunk[told..at]);
                    told = at;
                    // Where a command begins on the screen is read from the engine, there.
                    let mut row = 0;
                    if m == vt::ShellMark::Run {
                        self.with_engine("feed", |e| e.feed(&chunk[fed..at]));
                        fed = at;
                        row = self.engine.as_ref().map_or(1, |e| e.cursor_report().0).saturating_sub(1) as u16;
                    }
                    self.commands.mark(m, claude_agent::clock::now_ms(), self.size, row);
                }
                Mark::Kitty(_) => unreachable!("a chunk is split at kitty changes"),
            }
        }
        self.commands.output(&chunk[told..]);
        // The rest may hold plain lines back (`Engine::feed_deferred`): whatever reads the engine
        // settles it first (a snapshot, a query's reply after `feed`, a resize).
        self.with_engine("feed", |e| e.feed_deferred(&chunk[fed..]));
        self.scrollback.push(&chunk);
        self.delivered += chunk.len() as u64;
        chunk.end = self.delivered;
        if let Some(saver) = &self.saver {
            saver.output(self.info.session_id, now, self.heavy(now), self.delivered);
        }
        if let Some(peeks) = &self.peek {
            peeks.output(self.info.session_id, self.delivered, now);
        }
        self.view_moved(now);
        let replies = Bytes::from(replies);
        chunk.replies = replies.clone();
        self.broadcast(Event::Output(self.info.session_id, chunk));
        let since = self.undelivered_since.take().unwrap_or(now);
        if !self.subscribers.values().any(Subscriber::is_live) {
            if !replies.is_empty() {
                // The real clock, not `now`: whatever ran since that was decided counts too.
                let (n, longest) = self.reply_waits;
                self.reply_waits = (n + 1, longest.max(Instant::now().saturating_duration_since(since)));
            }
            self.answer(&replies);
        }
    }

    /// The agent in it now by `facts`: its own, the one its program reports itself (typed at a
    /// shell's prompt), or the Claude linked in a shell. The last is not in
    /// [`crate::agents::phase_of`], whose callers type and record by a tab's own kind.
    fn agent_by(&self, facts: &Facts, hub: Option<&Arc<LinkHub>>) -> Option<&'static dyn crate::agents::Adapter> {
        crate::agents::for_session(&self.info).or_else(|| crate::agents::reported(&self.info, facts)).or_else(|| {
            // Lock order: `sessions`, then the hub's `links`.
            let linked = self.typed.is_none() && hub?.links.lock().unwrap().get(&self.info.session_id).is_some_and(|l| l.state == LinkState::Linked);
            linked.then(|| crate::agents::for_program(Program::Claude)).flatten()
        })
    }

    fn hub(&self) -> Option<Arc<LinkHub>> {
        self.links.clone().or_else(|| self.shell_hub.as_ref().and_then(std::sync::Weak::upgrade))
    }

    /// Tells what it is doing now, as settled (`sessions` locked): the triggers, while something
    /// listens, and the phones.
    fn tell_state(&self) {
        let Some(h) = self.hub().filter(|_| self.info.alive) else { return };
        let (facts, id, now) = (self.settler.settled().0, self.info.session_id, claude_agent::clock::now_ms());
        let agent = self.agent_by(facts, Some(&h));
        let phase = agent.and_then(|a| a.phase(facts));
        if h.triggers.active() {
            h.triggers.phase(id, phase, now);
        }
        h.tabs.tell(id, agent.map(|a| a.id()), phase, now);
    }

    /// It is asking its user something: settled, or as of the last output (a question just drawn has
    /// not settled yet).
    fn asking(&self) -> bool {
        let hub = self.hub();
        let asks = |f| self.agent_by(f, hub.as_ref()).and_then(|a| a.phase(f)) == Some(timeline::capture::Phase::NeedsYou);
        asks(self.settler.settled().0) || asks(self.settler.raw())
    }

    /// How many attached pictures its screen shows.
    fn pictures_shown(&mut self) -> usize {
        let grid = self.with_engine("remote", |e| {
            e.settle();
            timeline::frame::Grid::copy(e)
        });
        grid.map_or(0, |g| timeline::frame::Frame::build(&g).lines.iter().map(|l| crate::photos::pictures(&crate::remote::row_text(l))).sum())
    }

    /// Its screen may have changed (`sessions` locked).
    fn view_moved(&self, now: Instant) {
        if let Some(views) = &self.view {
            views.with(|b| b.moved(self.info.session_id, now));
        }
    }

    /// Sends whatever output is held, due or not (before `Exited`).
    fn flush(&mut self, now: Instant) {
        if let Some(chunk) = self.out.take() {
            self.deliver(chunk, now);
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
            Subscriber::Hidden(h) => h.notice(&ev, &mut owed),
        });
        self.answer(&owed);
    }

    /// Removes a lane or channel subscriber; a lane's unwritten queries are answered (see
    /// [`Lane`]). A hidden attachment is ended with [`SessionManager::detach_hidden`], which also
    /// closes the lane it may stream in after its session has ended.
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
        s.undelivered_since.get_or_insert(now);
        // Output frames end on whole characters (see the module docs): an incomplete UTF-8
        // sequence at the end of a read waits for the rest, in the next one.
        let joined;
        let bytes = if s.utf8_carry.is_empty() {
            bytes
        } else {
            joined = [std::mem::take(&mut s.utf8_carry).as_slice(), bytes].concat();
            &joined[..]
        };
        let (bytes, partial) = bytes.split_at(bytes.len() - partial_utf8_tail(bytes));
        s.utf8_carry.extend_from_slice(partial);
        if bytes.is_empty() {
            return;
        }
        match s.out.push(id, now, bytes) {
            Push::Send(chunk) => s.deliver(chunk, now),
            Push::Hold(Some(due)) => {
                if !timers.arm(sessions, due, id) {
                    s.flush(now);
                }
            }
            Push::Hold(None) => {}
        }
    }
}

/// The length of the incomplete UTF-8 sequence `bytes` ends with, 0 if none: a lead byte among
/// the last three that promises more bytes than follow it. Anything else (ASCII, a complete
/// sequence, stray continuation bytes, bytes no UTF-8 starts with) is left as it is.
fn partial_utf8_tail(bytes: &[u8]) -> usize {
    for back in 1..=bytes.len().min(3) {
        let b = bytes[bytes.len() - back];
        if b & 0xc0 == 0x80 {
            continue; // a continuation byte: its lead is further back
        }
        let need = match b {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return 0,
        };
        return if back < need { back } else { 0 };
    }
    0
}

/// The waiter thread's exit callback (runs once, after the output has drained).
/// The calling thread at below-normal priority while it lives (a brief never competes with
/// sessions' output); normal again after.
pub(crate) struct BelowNormal;

impl BelowNormal {
    pub(crate) fn enter() -> Self {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        // SAFETY: the pseudo-handle of the calling thread.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        BelowNormal
    }
}

impl Drop for BelowNormal {
    fn drop(&mut self) {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_NORMAL};
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL) };
    }
}

/// An isolated tab's own worktree folder (`claude --worktree <name>`): the Claude worktree its start
/// folder is in (a Resume started there), else `<the repository of its start folder>\.claude\worktrees\<name>`.
/// None for a tab with no worktree.
fn own_worktree(info: &kaava_ipc::SessionInfo) -> Option<String> {
    use crate::agents::claude::worktree;
    let name = &info.worktree.as_ref()?.name;
    let cwd = std::path::Path::new(info.cwd.as_deref()?);
    let top = match worktree::worktree_home(cwd) {
        Some(h) => h.top,
        None => worktree::folder(&worktree::repo_root(cwd)?, name),
    };
    Some(top.to_string_lossy().into_owned())
}

/// Agent `agent`'s folder for a tab started now with `profile`: the user's own environment, then what the
/// profile sets (`CODEX_HOME`, `CLAUDE_CONFIG_DIR`), as the tab gets it (found 2026-12-29: a Resume
/// looked in the usual folder only). Its keys stay sealed: none names a folder.
fn home_with(agent: &dyn crate::agents::Adapter, profile: Option<&kaava_ipc::Profile>) -> Option<std::path::PathBuf> {
    let plain = profile.map(|p| {
        let mut p = p.clone();
        p.set.retain(|v| v.secret_id.is_none());
        p
    });
    let env = crate::environment::user_environment().ok().and_then(|user| crate::environment::apply(user, plain.as_ref(), &crate::environment::NoSecrets).ok());
    let Some(mut applied) = env else { return agent.home(None) };
    let home = agent.home(Some(&applied.env));
    crate::environment::zero_env(&mut applied.env);
    home
}

fn no_transcript(m: &kaava_ipc::ServerMsg) -> bool {
    matches!(m, kaava_ipc::ServerMsg::ResumeRefused { reason: kaava_ipc::ResumeRefusal::NoTranscript, .. })
}

/// One Resume of a conversation at a time, from its checks until its new tab is linked: two at once
/// both passed the checks, and two processes wrote one conversation (found 2026-12-29).
#[derive(Default)]
struct Resuming {
    now: Mutex<std::collections::HashSet<String>>,
    freed: Condvar,
}

struct ResumeTurn<'a>(&'a Resuming, String);

impl Resuming {
    /// Waits until no other Resume of `conv` runs (`None`: nothing to wait for).
    fn turn(&self, conv: Option<&str>) -> Option<ResumeTurn<'_>> {
        let conv = conv?.to_owned();
        let mut now = self.now.lock().unwrap_or_else(|e| e.into_inner());
        while now.contains(&conv) {
            now = self.freed.wait(now).unwrap_or_else(|e| e.into_inner());
        }
        now.insert(conv.clone());
        Some(ResumeTurn(self, conv))
    }
}

impl Drop for ResumeTurn<'_> {
    fn drop(&mut self) {
        self.0.now.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.1);
        self.0.freed.notify_all();
    }
}

fn resume_mode(mode: kaava_ipc::ResumeMode) -> crate::agents::ResumeMode {
    match mode {
        kaava_ipc::ResumeMode::Resume => crate::agents::ResumeMode::Resume,
        kaava_ipc::ResumeMode::Fork => crate::agents::ResumeMode::Fork,
        kaava_ipc::ResumeMode::Choose => crate::agents::ResumeMode::Choose,
    }
}

/// Claude tabs' links (Task 10): the pid-file watch, each tab's link as last told, and the
/// connections that watch them. A new conversation is a new `agent_links` row, written at once (a
/// crash keeps the last id); a moved folder updates the row it has.
pub struct LinkHub {
    /// Each adapter's linker, made at its first tab (the adapters plan, Task A3): none while no
    /// agent tab has run.
    linkers: Mutex<Vec<(&'static str, Arc<dyn crate::agents::link::Linker>)>>,
    me: Weak<LinkHub>,
    /// The Spy (its plan, Task 4): linked tabs' agents, read-only.
    spy: Arc<claude_agent::spy_watch::SpyHub>,
    /// Finished agents' result cards (kaava-native's Step 3), read as the Spy says they ended.
    cards: Arc<crate::card_hub::CardHub>,
    /// The collision radar (its plan): the files the Spy sees the agents edit.
    radar: Arc<crate::radar::Radar>,
    /// The build and test runs the Spy sees the agents make (its plan, Task 11), per worktree.
    checks: Arc<crate::checks::book::Book>,
    /// The quota forecaster's usage service (its plan, Task 5), once started
    /// ([`SessionManager::start_usage`]): told each link and each end.
    usage: std::sync::OnceLock<Arc<crate::usage::service::UsageHub>>,
    /// The composer's receipts from the transcript (the controller plan, M1.2), fed by the Spy.
    receipts: Arc<claude_agent::receipts::Receipts>,
    links: Mutex<HashMap<SessionId, AgentLink>>,
    listeners: Mutex<Vec<Arc<Backlog>>>,
    sessions: Weak<Mutex<HashMap<SessionId, Session>>>,
    store: Mutex<Option<Arc<Store>>>,
    /// Isolate's new tabs, watched for the evidence of the move (the radar plan, Task 7).
    isolations: Mutex<Vec<IsolateWatch>>,
    /// The trigger feed (the phone companion plan, Task 3): told each settled change, exit and
    /// kill, and quiet (one atomic load) while no push channel or client listens.
    triggers: Arc<crate::notify::triggers::TriggerHub>,
    /// What each tab is doing, for phones (Kaava Remote).
    tabs: crate::desk::TabStates,
    /// How many agents each tab sent out work now, and the number of that count's last change; no
    /// entry: none ever.
    helpers: Mutex<HashMap<SessionId, (u32, u64)>>,
    /// Each Claude tab's Remote Control link (the phone companion plan, CP13), sent to `listeners`.
    remote: crate::remote_link::RemoteLinks,
    /// The playbook runner (the controller plan, M2.2): told the receipts, each settled change,
    /// exit, Hold, Spy state and Isolate; it types nothing and has no thread or timer.
    runs: Arc<crate::playbooks::hub::RunHub>,
    /// Told each tab whose link changed (its folder known now): the Chief of Staff's watch.
    on_link: Mutex<Option<LinkHook>>,
    /// Claude started inside shell tabs (`claude` typed at the prompt): found and linked as a
    /// Claude tab's process is, until it exits.
    shells: Arc<claude_agent::shell_claude::ShellClaudes>,
    /// Orders a shell tab's link reports and its release (see [`LinkHub::changed`]).
    shell_gate: Mutex<()>,
    /// Plain shell tabs an agent typed at their prompt is followed in, and which.
    typed: Mutex<HashMap<SessionId, &'static str>>,
    /// Each tab of an agent that is not Claude: the agent and its folder, from its spawn or its adoption
    /// (its transcript is found there).
    others: Mutex<HashMap<SessionId, (&'static dyn crate::agents::Adapter, std::path::PathBuf)>>,
    /// Each such tab's call now, once linked (2026-12-20).
    pub calls: Arc<crate::agents::calls::CallSpy>,
    /// Codex runs that tabs' Claudes send out.
    sent: Arc<crate::agents::codex::sent::SentRuns>,
    /// The hook feed (M8, `crate::hook_hub`): its intake listens while the `agent_hooks`
    /// setting is on.
    pub(crate) hooks: Arc<crate::hook_hub::HookHub>,
}

/// What [`SessionManager::on_link`] is told: a tab whose link changed.
pub type LinkHook = Arc<dyn Fn(SessionId) + Send + Sync>;

/// How an isolated session's worktree is named (`worktree.rs` names it; Kaava adds only
/// `--worktree <name>`).
enum Isolation<'a> {
    /// For a session (this one, or the one named: Isolate's) and the user's words.
    For(Option<SessionId>, &'a str),
    /// From a base of Kaava's own (a playbook run's step).
    Named(&'a str),
}

/// Isolate's plan for a session, as last sent ([`SessionManager::isolate_check`]).
#[derive(Debug, Clone)]
struct IsolatePlanned {
    plan_id: String,
    name: String,
}

/// An Isolate's new tab `new`, for session `from`, watched until its link is seen in `folder`.
struct IsolateWatch {
    from: SessionId,
    new: SessionId,
    folder: std::path::PathBuf,
    branch: String,
    sink: Arc<Backlog>,
    last: Option<kaava_ipc::IsolatePending>,
}

/// M8: what the hook feed asks of the session manager.
impl crate::hook_hub::Sessions for LinkHub {
    fn processes(&self, id: SessionId) -> Option<claude_agent::shell_claude::TabProcesses> {
        if let Some(p) = self.shells.processes(id) {
            return Some(p);
        }
        let map = self.sessions.upgrade()?;
        let m = map.lock().unwrap();
        let s = m.get(&id)?;
        let Pty::Running(h) = &s.pty else { return None };
        let root = h.child()?;
        // A Claude tab's own process is its Claude; any other program follows none.
        Some((root, (s.info.program == Program::Claude).then_some(root)))
    }

    fn conversation(&self, id: SessionId, conv: &str, cwd: Option<String>) {
        // Another agent's tab: Claude's hook names no conversation of its.
        if self.others.lock().unwrap().contains_key(&id) {
            return;
        }
        let link = self.links.lock().unwrap().get(&id).cloned();
        match link {
            // A tab whose Claude is followed: the hook names its conversation at once (a first, or
            // after `/clear` or `/resume`), as its pid file would.
            Some(l) if l.conversation_id.as_deref() != Some(conv) => self.changed(id, LinkChange::Linked { id: conv.to_owned(), cwd, new_conversation: true }),
            Some(_) => {}
            // A shell's Claude not found yet: its pid files are looked at now.
            None => self.shells.look_now(id),
        }
    }

    fn spy_changed(&self, id: SessionId) {
        self.spy.refresh(id);
    }

    fn live(&self) -> Vec<SessionId> {
        self.sessions.upgrade().map(|m| m.lock().unwrap().iter().filter(|(_, s)| s.info.alive).map(|(id, _)| *id).collect()).unwrap_or_default()
    }
}

/// From the end of the last agent a tab sent out to the tab being done: its agent is told of that end,
/// and mostly goes on with what came back.
const HELPERS_OVER: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(10) };

/// The agents `state`'s lead sent out that work now: its own, and those of another kind.
fn helpers_in(state: &kaava_ipc::SpyState) -> u32 {
    let works = |s: &kaava_ipc::ChildState| *s == kaava_ipc::ChildState::Working;
    let n = state.children.iter().filter(|c| works(&c.state)).count() + state.sent.iter().filter(|r| works(&r.state)).count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl LinkHub {
    /// `n` agents that tab `id` sent out work now: the phones and the triggers are told, of the last
    /// one's end [`HELPERS_OVER`] after it, if none has started since.
    fn helpers_now(&self, id: SessionId, n: u32) {
        let mut all = self.helpers.lock().unwrap();
        let (was, turn) = all.get(&id).copied().unwrap_or_default();
        if was == n {
            return;
        }
        all.insert(id, (n, turn + 1));
        if n > 0 {
            self.tell_helpers(id, n);
            return;
        }
        let me = self.me.clone();
        let _ = std::thread::Builder::new().name("helpers-over".into()).spawn(move || {
            std::thread::sleep(HELPERS_OVER);
            let Some(h) = me.upgrade() else { return };
            // Told with the lock held, so a new one's start can't be told before this end.
            let all = h.helpers.lock().unwrap();
            if all.get(&id) == Some(&(0, turn + 1)) {
                h.tell_helpers(id, 0);
            }
        });
    }

    fn tell_helpers(&self, id: SessionId, n: u32) {
        let now = claude_agent::clock::now_ms();
        self.tabs.helpers(id, n, now);
        self.triggers.busy(id, n > 0, now);
    }

    /// Tab `id`'s conversation, its transcript, and whose it is (blocking; no lock held).
    fn talk_file(&self, id: SessionId) -> Option<(String, std::path::PathBuf, crate::agents::talk::Kind)> {
        let other = self.others.lock().unwrap().get(&id).cloned();
        let link = self.links.lock().unwrap().get(&id).cloned()?;
        let start = self.sessions.upgrade()?.lock().unwrap().get(&id).and_then(|s| s.info.cwd.clone());
        let now = link.conversation_id?;
        let (path, kind) = if let Some((agent, home)) = other {
            (agent.transcript(&home, &now, None)?, agent.talk()?)
        } else {
            let claude = crate::agents::for_program(Program::Claude)?;
            (claude.transcript(&claude.home(None)?, &now, link.cwd.as_deref().or(start.as_deref()))?, crate::agents::talk::Kind::Claude)
        };
        Some((now, path, kind))
    }

    fn new(sessions: &Sessions) -> Arc<Self> {
        let hooks_hub = crate::hook_hub::HookHub::new();
        let hub = Arc::new_cyclic(|me: &Weak<LinkHub>| {
            let spy = claude_agent::spy_watch::SpyHub::new();
            // The other agents' tabs' calls, told through the same hub (2026-12-20).
            let to_spy = Arc::downgrade(&spy);
            let calls = crate::agents::calls::CallSpy::new(Box::new(move |id, state| {
                if let Some(s) = to_spy.upgrade() {
                    s.publish_other(id, state);
                }
            }));
            // Codex runs a tab's Claude sends out: its state is told again when one changes.
            let to_spy = Arc::downgrade(&spy);
            let sent = crate::agents::codex::sent::SentRuns::new(
                crate::agents::codex::codex_home(None),
                Box::new(move |id| {
                    if let Some(s) = to_spy.upgrade() {
                        s.refresh(id);
                    }
                }),
            );
            let radar = crate::radar::Radar::new();
            let feed = Arc::downgrade(&radar);
            let hooks_feed = Arc::downgrade(&hooks_hub);
            spy.on_touch(Arc::new(move |id, touches| {
                if let Some(h) = hooks_feed.upgrade() {
                    h.touched(id, &touches);
                }
                if let Some(r) = feed.upgrade() {
                    r.touched(id, &touches, claude_agent::clock::now_ms());
                }
            }));
            // A disk change is judged once the Spy has read past it (the radar's L2): how far it
            // has, and each read it hands over.
            let feed = Arc::downgrade(&radar);
            spy.on_read(Arc::new(move || {
                if let Some(r) = feed.upgrade() {
                    r.spy_read();
                }
            }));
            let reader = Arc::downgrade(&spy);
            radar.on_spy(Arc::new(move |ids: &[kaava_ipc::SessionId]| reader.upgrade().map_or_else(|| vec![None; ids.len()], |s| s.read_through(ids))));
            // The composer's receipts (M1.2): the prompts the Spy reads, matched to what was typed.
            let receipts = claude_agent::receipts::Receipts::new();
            let said = Arc::downgrade(&receipts);
            spy.on_prompt(Arc::new(move |id, prompts| {
                if let Some(r) = said.upgrade() {
                    r.prompts(id, &prompts);
                }
            }));
            // The build and test runs the Spy reads (its plan, Task 11), into the checks' book.
            let checks = crate::checks::book::Book::new();
            let book = Arc::downgrade(&checks);
            spy.on_checks(Arc::new(move |id, runs| {
                if let Some(b) = book.upgrade() {
                    b.record(id, &runs);
                }
            }));
            // The playbook runner (the controller plan, M2.2): a run's sends by their receipts, its
            // tabs' subagents and permission modes by the Spy's states.
            let runs = crate::playbooks::hub::RunHub::new();
            let told = Arc::downgrade(&runs);
            receipts.on_receipt(Arc::new(move |id, session, state| {
                if let Some(r) = told.upgrade() {
                    r.receipt(id, session, state);
                }
            }));
            let told = Arc::downgrade(&runs);
            let files = Arc::downgrade(&spy);
            let own = me.clone();
            let hub = me.clone();
            let cards = crate::card_hub::CardHub::new(
                Box::new(move |id, child| files.upgrade()?.child_file(id, child)),
                Box::new(move |id| own.upgrade()?.talk_file(id)),
            );
            let made = Arc::downgrade(&cards);
            spy.on_state(Arc::new(move |id, state| {
                if let Some(r) = told.upgrade() {
                    r.spy(id, state);
                }
                if let Some(c) = made.upgrade() {
                    c.spy(id, state);
                }
                if let Some(h) = hub.upgrade() {
                    h.helpers_now(id, helpers_in(state));
                }
            }));
            LinkHub { linkers: Mutex::default(), me: me.clone(), spy, cards, radar, checks, receipts, usage: std::sync::OnceLock::new(), links: Mutex::default(), listeners: Mutex::default(), sessions: Arc::downgrade(sessions), store: Mutex::default(), isolations: Mutex::default(), triggers: crate::notify::triggers::TriggerHub::new(), tabs: crate::desk::TabStates::default(), helpers: Mutex::default(), remote: crate::remote_link::RemoteLinks::default(), runs, on_link: Mutex::default(), shells: claude_agent::shell_claude::ShellClaudes::new(), shell_gate: Mutex::new(()), typed: Mutex::default(), others: Mutex::default(), calls, sent, hooks: hooks_hub }
        });
        // M8: the hook feed asks the tabs' processes and conversations of this hub, and adds what
        // it knows to the Spy's states.
        let me: Weak<dyn crate::hook_hub::Sessions> = Arc::downgrade(&hub) as Weak<LinkHub>;
        hub.hooks.wire(me);
        let feed = Arc::downgrade(&hub.hooks);
        let sent = Arc::downgrade(&hub.sent);
        hub.spy.decorate(Arc::new(move |id, s| {
            let hooked = feed.upgrade().and_then(|h| h.decorate(id, s));
            sent.upgrade().and_then(|r| r.decorate(id, hooked.as_ref().unwrap_or(s))).or(hooked)
        }));
        let (adopt, release) = (Arc::downgrade(&hub), Arc::downgrade(&hub));
        hub.shells.hooks(
            Box::new(move |id, pid, start, home: &std::path::Path| adopt.upgrade().is_some_and(|h| h.adopt_shell(id, pid, start, home))),
            Box::new(move |id| {
                if let Some(h) = release.upgrade() {
                    h.release_shell(id);
                }
            }),
        );
        hub
    }

    /// Shell tab `id` follows Claude process `pid` (created at `start`) started in it, its Claude
    /// folder `home`: linked as a Claude tab's process is ([`Self::follow_process`]). False if the
    /// tab ended or is no plain shell.
    fn adopt_shell(&self, id: SessionId, pid: u32, start: u64, home: &std::path::Path) -> bool {
        let Some(agent) = crate::agents::adapter("claude") else { return false };
        let Some(map) = self.sessions.upgrade() else { return false };
        let cwd = {
            let mut m = map.lock().unwrap();
            let Some(s) = m.get_mut(&id) else { return false };
            if !s.info.alive || s.info.program != Program::Shell || s.info.agent.is_some() {
                return false;
            }
            s.links = self.me.upgrade();
            s.child_pid = Some(pid);
            s.info.cwd.clone()
        };
        self.follow_process(agent, id, home, (pid, start), (false, None), None, cwd);
        // The tab may have ended meanwhile (its exit undid what was there before this started):
        // undone here, and not adopted.
        if !map.lock().unwrap().get(&id).is_some_and(|s| s.info.alive) {
            self.release_shell(id);
            return false;
        }
        true
    }

    /// Shell tab `id` has `agent` running in it (typed at its prompt): its link is followed by that
    /// agent's linker as its own tab's is, from a little before it was seen ([`TYPED_SLACK`]: a session
    /// is dated from its agent's start, and the report comes a moment after). Never stored: the tab is
    /// still a shell. Nothing if the tab ended, or the agent left it, meanwhile.
    fn adopt_typed(&self, id: SessionId, agent: &'static dyn crate::agents::Adapter, home: &std::path::Path, cwd: Option<String>) {
        let _gate = self.shell_gate.lock().unwrap();
        let Some(map) = self.sessions.upgrade() else { return };
        let shell = match map.lock().unwrap().get(&id) {
            Some(s) if s.info.alive && s.typed.is_some_and(|a| a.id() == agent.id()) => s.shell_process,
            _ => return,
        };
        if self.typed.lock().unwrap().insert(id, agent.id()).is_some() {
            return;
        }
        // The shell may have moved since the tab opened: the running agent knows its own folder. Looked for
        // first (it takes a while): said to be pending, the tab is followed at once.
        let running = shell.and_then(|s| agent.running(s));
        self.set(id, AgentLink { state: LinkState::Pending, conversation_id: None, cwd: None });
        self.others.lock().unwrap().insert(id, (agent, home.to_path_buf()));
        if let Some(linker) = self.linker(agent) {
            let cwd = running.as_ref().and_then(|c| c.cwd.clone()).or(cwd);
            // Its own start where it is known: a session made before it, a moment ago, is another's.
            let ago = running.as_ref().map_or(TYPED_SLACK, |c| Duration::from_millis(crate::agents::clock::now_ms().saturating_sub(c.since())));
            let spawned = Instant::now().checked_sub(ago).unwrap_or_else(Instant::now);
            linker.track(crate::agents::link::TabProcess { id, pid: 0, proc_start: 0, spawned, cwd: cwd.clone() }, home, None);
            if let (Some(running), Some(cwd)) = (running, cwd) {
                self.find_resumed(id, agent, home, running, cwd);
            }
        }
    }

    /// Links shell tab `id` to the conversation the agent typed in it goes on with
    /// ([`crate::agents::Adapter::resumes`]), once it can be told: looked for on a thread, ever less often,
    /// until it is found or that agent ended.
    fn find_resumed(&self, id: SessionId, agent: &'static dyn crate::agents::Adapter, home: &std::path::Path, running: crate::agents::typed::Running, cwd: String) {
        let Some(find) = agent.resumes(&running.args) else { return };
        let (me, home) = (self.me.clone(), home.to_path_buf());
        let _ = std::thread::Builder::new().name("agent-resumed".into()).spawn(move || {
            let mut wait = Duration::from_millis(250);
            while running.lives() {
                let Some(hub) = me.upgrade() else { return };
                let taken = {
                    let links = hub.links.lock().unwrap();
                    if links.get(&id).is_none_or(|l| l.state == LinkState::Linked) {
                        return;
                    }
                    links.iter().filter(|(other, _)| **other != id).filter_map(|(_, l)| l.conversation_id.clone()).collect()
                };
                if let Some(m) = find(&home, &cwd, running.since(), &taken) {
                    {
                        let _gate = hub.shell_gate.lock().unwrap();
                        if hub.typed.lock().unwrap().get(&id) != Some(&agent.id()) || !running.lives() {
                            return;
                        }
                        if let Some(l) = hub.linker(agent) {
                            l.track(crate::agents::link::TabProcess { id, pid: 0, proc_start: 0, spawned: Instant::now(), cwd: Some(cwd.clone()) }, &home, Some((m.id.clone(), Some(m.cwd.clone()))));
                        }
                    }
                    hub.changed(id, LinkChange::Linked { id: m.id, cwd: Some(m.cwd), new_conversation: false });
                    return;
                }
                drop(hub);
                std::thread::sleep(wait);
                wait = (wait * 2).min(Duration::from_secs(8));
            }
        });
    }

    /// Shell tab `id`'s typed agent left it (its report cleared, its process or the tab ended), unless it
    /// is `now`: its link is undone, told as `not_linked`.
    fn release_typed(&self, id: SessionId, now: Option<&'static dyn crate::agents::Adapter>) {
        let _gate = self.shell_gate.lock().unwrap();
        {
            let mut typed = self.typed.lock().unwrap();
            if typed.get(&id).is_none_or(|was| now.is_some_and(|a| a.id() == *was)) {
                return;
            }
            typed.remove(&id);
        }
        for l in self.linkers_now() {
            l.untrack(id);
        }
        self.others.lock().unwrap().remove(&id);
        self.calls.ended(id);
        if let Some(u) = self.usage.get() {
            u.ended(id);
        }
        self.links.lock().unwrap().remove(&id);
        let mut listeners = self.listeners.lock().unwrap();
        listeners.retain(|b| !b.is_finished());
        for b in listeners.iter() {
            b.send(kaava_ipc::ServerMsg::Link { session_id: id, link: AgentLink { state: LinkState::NotLinked, conversation_id: None, cwd: None } });
        }
    }

    /// Shell tab `id`'s Claude exited (the tab lives on): everything [`Self::adopt_shell`] started
    /// stops (its unfinished agents are lost), and its link is forgotten, told as `not_linked` (a
    /// client that connects later is told nothing of it: its link is gone). Under the shell gate
    /// ([`Self::changed`]).
    fn release_shell(&self, id: SessionId) {
        let _gate = self.shell_gate.lock().unwrap();
        // M8: its asks close, its turn is Ended (its agents' results stay until the tab closes).
        self.hooks.claude_ended(id);
        for l in self.linkers_now() {
            l.untrack(id);
        }
        self.spy.ended(id);
        self.sent.ended(id);
        self.radar.ended(id);
        self.checks.ended(id, claude_agent::clock::now_ms());
        if let Some(u) = self.usage.get() {
            u.ended(id);
        }
        if let Some(map) = self.sessions.upgrade()
            && let Some(s) = map.lock().unwrap().get_mut(&id)
        {
            s.links = None;
            s.child_pid = None;
        }
        self.links.lock().unwrap().remove(&id);
        let mut listeners = self.listeners.lock().unwrap();
        listeners.retain(|b| !b.is_finished());
        for b in listeners.iter() {
            b.send(kaava_ipc::ServerMsg::Link { session_id: id, link: AgentLink { state: LinkState::NotLinked, conversation_id: None, cwd: None } });
        }
    }

    /// Follows Claude process `pid` (`(pid, creation time)`) of tab `id`, `agent`'s folder `dir`:
    /// the Spy and the radar (`isolated`: its own copy from its start; `own`: its own worktree),
    /// its link (`known`: a Resume's, linked from the start), and its linker. A Claude tab's at its
    /// spawn; a shell tab's when a Claude is found started in it.
    #[allow(clippy::too_many_arguments)]
    fn follow_process(&self, agent: &'static dyn crate::agents::Adapter, id: SessionId, dir: &std::path::Path, (pid, proc_start): (u32, u64), (isolated, own): (bool, Option<String>), known: Option<(String, Option<String>)>, cwd: Option<String>) {
        let now = Instant::now();
        let view = match known.clone() {
            Some((conv, cwd)) => AgentLink { state: LinkState::Linked, conversation_id: Some(conv), cwd },
            None => AgentLink { state: LinkState::Pending, conversation_id: None, cwd: None },
        };
        // The Spy and the radar follow only an adapter whose transcript the Spy reads (Claude's; the
        // others' calls are read by `agents::calls`).
        if agent.caps().transcript {
            self.spy.claude_tab(id, dir, proc_start);
            self.sent.claude_tab(id, dir);
            // The radar: an isolated session (`--worktree`) is in its own copy from its start.
            self.radar.claude_tab(id, isolated);
            // Its own worktree's folder (E2E run 2): its transcript may be under that folder's name
            // (the Spy, so the receipts), and its edits there are its own copy's (the radar).
            self.spy.own_worktree(id, own.clone());
            self.radar.own_worktree(id, own.as_deref());
        }
        self.set(id, view.clone());
        // A Resume is linked from the start: its conversation is spied on at once.
        if let (LinkState::Linked, Some(conv)) = (view.state, view.conversation_id.as_deref()) {
            self.spy.linked(id, conv, view.cwd.clone());
            self.sent.linked(id, conv);
            self.cards.linked(id, conv);
            self.radar.linked(id, view.cwd.as_deref());
            if let Some(u) = self.usage.get() {
                u.linked(id, conv);
            }
        }
        if agent.program() == Program::Shell {
            self.others.lock().unwrap().insert(id, (agent, dir.to_path_buf()));
            if let (LinkState::Linked, Some(conv)) = (view.state, view.conversation_id.as_deref()) {
                self.calls.linked(id, agent, dir, conv);
            }
        }
        if let Some(linker) = self.linker(agent) {
            linker.track(crate::agents::link::TabProcess { id, pid, proc_start, spawned: now, cwd }, dir, known);
        }
    }

    /// `agent`'s linker, made now if it is its first tab: told to report each change here, its
    /// statuses wired to the Spy and the radar. `None`: its tabs are never linked.
    fn linker(&self, agent: &'static dyn crate::agents::Adapter) -> Option<Arc<dyn crate::agents::link::Linker>> {
        let mut linkers = self.linkers.lock().unwrap();
        if let Some((_, l)) = linkers.iter().find(|(id, _)| *id == agent.id()) {
            return Some(Arc::clone(l));
        }
        let (hub, map) = (self.me.clone(), self.sessions.clone());
        let report = Box::new(move |id, change| {
            if let Some(h) = hub.upgrade() {
                h.changed(id, change);
            }
        });
        let linker: Arc<dyn crate::agents::link::Linker> = Arc::from(agent.linker(report, Box::new(move |id| at_prompt(&map, id)))?);
        let (waits, busy) = (Arc::downgrade(&self.spy), Arc::downgrade(&self.radar));
        let hooks = Arc::downgrade(&self.hooks);
        linker.on_status(Box::new(move |id, waiting, status| {
            if let Some(h) = hooks.upgrade() {
                h.waiting(id, waiting.as_deref());
            }
            if let Some(s) = waits.upgrade() {
                s.waiting(id, waiting);
            }
            if let Some(r) = busy.upgrade() {
                r.activity(id, status.as_deref());
            }
        }));
        linkers.push((agent.id(), Arc::clone(&linker)));
        Some(linker)
    }

    /// The linkers made so far.
    fn linkers_now(&self) -> Vec<Arc<dyn crate::agents::link::Linker>> {
        self.linkers.lock().unwrap().iter().map(|(_, l)| Arc::clone(l)).collect()
    }

    fn changed(&self, id: SessionId, change: LinkChange) {
        // A plain shell tab's Claude (`shell_claude`): only while it is followed (a report after its
        // end is not), and never stored: the tab comes back as a shell. (Another agent's tab is a shell
        // program with its agent named: its own link, as ever.) Under the shell gate, which its
        // release takes too: a report is wholly before the release or dropped, never after it.
        let shell = self.sessions.upgrade().and_then(|m| m.lock().unwrap().get(&id).map(|s| s.info.program == Program::Shell && s.info.agent.is_none())).unwrap_or(false);
        if shell {
            let _gate = self.shell_gate.lock().unwrap();
            if self.shells.adopted(id) || self.typed.lock().unwrap().contains_key(&id) {
                self.changed_now(id, change, true);
            }
        } else {
            self.changed_now(id, change, false);
        }
    }

    /// [`Self::changed`]'s work; `shell`: a plain shell tab's Claude.
    fn changed_now(&self, id: SessionId, change: LinkChange, shell: bool) {
        let link = match &change {
            LinkChange::Linked { id: conv, cwd, .. } => AgentLink { state: LinkState::Linked, conversation_id: Some(conv.clone()), cwd: cwd.clone() },
            LinkChange::NotLinked => AgentLink { state: LinkState::NotLinked, conversation_id: None, cwd: None },
        };
        if let LinkChange::Linked { id: conv, cwd, .. } = &change {
            let other = self.others.lock().unwrap().get(&id).cloned();
            if let Some((agent, home)) = other {
                self.calls.linked(id, agent, &home, conv);
            }
            self.spy.linked(id, conv, cwd.clone());
            self.sent.linked(id, conv);
            self.cards.linked(id, conv);
            self.radar.linked(id, cwd.as_deref());
            if let Some(u) = self.usage.get() {
                u.linked(id, conv);
            }
        }
        if let LinkChange::Linked { id: conv, cwd, new_conversation } = change {
            let key = self.sessions.upgrade().and_then(|m| m.lock().unwrap().get(&id).and_then(|s| s.info.key.clone())).filter(|_| !shell);
            let store = self.store.lock().unwrap().clone();
            if let (Some(store), Some(key)) = (store, key) {
                store.submit(move |db| log_failure("a Claude tab's link", records::link_seen(db, &key, &conv, cwd.as_deref(), new_conversation)));
            }
        }
        self.set(id, link.clone());
        // Where the tab works is known now (a `--worktree` tab's worktree exists once Claude links):
        // the Chief of Staff's watch reads its lead's worktree from here (E2E run 3). No lock held.
        let told = self.on_link.lock().unwrap().clone();
        if let Some(f) = told {
            f(id);
        }
        // An Isolate's new tab: its link is the evidence (the radar plan, Task 7).
        self.isolation_seen(id, &link);
        // A message held for a tab still starting (MC7's new tab) is checked again once it links
        // (or never will). `links` is not held here (see `Session::recipient`'s lock order).
        if let Some(map) = self.sessions.upgrade()
            && let Some(s) = map.lock().unwrap().get_mut(&id)
        {
            s.retry_held(Instant::now());
            s.tell_state();
        }
    }

    fn set(&self, id: SessionId, link: AgentLink) {
        self.links.lock().unwrap().insert(id, link.clone());
        let mut listeners = self.listeners.lock().unwrap();
        listeners.retain(|b| !b.is_finished());
        for b in listeners.iter() {
            b.send(kaava_ipc::ServerMsg::Link { session_id: id, link: link.clone() });
        }
    }

    // ---- Isolate's evidence (the radar plan, Task 7; radar/isolate.rs `evidence`) ----

    /// Watches Isolate's new tab `w.new` for the move's evidence (and looks at its link now: it may
    /// have linked already).
    fn watch_isolation(&self, w: IsolateWatch) {
        let new = w.new;
        self.isolations.lock().unwrap().push(w);
        let link = self.links.lock().unwrap().get(&new).cloned();
        if let Some(link) = link {
            self.isolation_seen(new, &link);
        }
    }

    /// Tab `id`'s link changed: for an Isolate's new tab, `isolated` once it's inside its worktree,
    /// else `isolate_pending` when the reason changes. A tab that will never link is let go.
    fn isolation_seen(&self, id: SessionId, link: &AgentLink) {
        use crate::radar::isolate::{Evidence, evidence};
        let mut ws = self.isolations.lock().unwrap();
        ws.retain_mut(|w| {
            if w.sink.is_finished() {
                return false;
            }
            if w.new != id {
                return true;
            }
            match evidence(link.state, link.cwd.as_deref(), &w.folder) {
                Evidence::Isolated => {
                    w.sink.send(kaava_ipc::ServerMsg::Isolated { session_id: w.from, new_session_id: w.new, worktree: w.folder.to_string_lossy().into_owned(), branch: w.branch.clone() });
                    // A run naming the old tab asks once before its next steps go to the new one (MC15).
                    self.runs.isolated(w.from, w.new);
                    false
                }
                Evidence::Pending(why) => {
                    if w.last != Some(why) {
                        w.last = Some(why);
                        w.sink.send(kaava_ipc::ServerMsg::IsolatePending { session_id: w.from, new_session_id: Some(w.new), reason: why });
                    }
                    why != kaava_ipc::IsolatePending::NotLinked
                }
            }
        });
    }

    /// Tab `id` ended: an Isolate's new tab not seen in its worktree is pending `ended`, and let go.
    fn isolation_ended(&self, id: SessionId) {
        self.isolations.lock().unwrap().retain(|w| {
            if w.new == id {
                w.sink.send(kaava_ipc::ServerMsg::IsolatePending { session_id: w.from, new_session_id: Some(w.new), reason: kaava_ipc::IsolatePending::Ended });
            }
            w.new != id
        });
    }

    /// The hook feed's variables for tab `id`'s environment (M8 D3); `None` while it is off.
    fn hook_env(&self, id: SessionId) -> Option<[(std::ffi::OsString, std::ffi::OsString); 3]> {
        self.hooks.env_for(id)
    }

    fn listen(&self, backlog: &Arc<Backlog>) {
        let links = self.links.lock().unwrap();
        let mut listeners = self.listeners.lock().unwrap();
        let mut known: Vec<_> = links.iter().collect();
        known.sort_by_key(|(id, _)| **id);
        for (id, link) in known {
            backlog.send(kaava_ipc::ServerMsg::Link { session_id: *id, link: link.clone() });
        }
        for (session_id, url) in self.remote.known() {
            backlog.send(kaava_ipc::ServerMsg::RemoteLink { session_id, url });
        }
        backlog.send(kaava_ipc::ServerMsg::LinksTold);
        listeners.push(Arc::clone(backlog));
    }

    /// Claude tab `id` (its key `key`) drew Remote Control link `url`: if it is new, every
    /// `watch_links` connection is told, and it is kept sealed (off this thread).
    fn remote_seen(&self, id: SessionId, key: Option<&str>, url: &str) {
        if !self.remote.seen(id, url) {
            return;
        }
        for b in self.listeners.lock().unwrap().iter() {
            b.send(kaava_ipc::ServerMsg::RemoteLink { session_id: id, url: url.to_owned() });
        }
        let store = self.store.lock().unwrap().clone();
        if let (Some(store), Some(key)) = (store, key) {
            let (key, url) = (key.to_owned(), url.to_owned());
            store.submit(move |db| log_failure("a Remote Control link", crate::remote_link::save(db, &key, &url)));
        }
    }
}

/// Whether Claude tab `id`'s terminal shows Claude at its prompt: a title set and the cursor shown
/// (the trust dialog hides it, C§4).
fn at_prompt(sessions: &Weak<Mutex<HashMap<SessionId, Session>>>, id: SessionId) -> bool {
    let Some(map) = sessions.upgrade() else { return false };
    let map = map.lock().unwrap();
    map.get(&id).is_some_and(|s| {
        let sig = s.vt.signals();
        sig.title.is_some() && !sig.cursor_hidden
    })
}

fn record_exit(sessions: &Sessions, id: SessionId, code: Option<u32>) {
    let released = {
        let mut map = sessions.lock().unwrap();
        map.get_mut(&id).map(|s| {
            let now = Instant::now();
            // An incomplete character the program never finished goes out as it is, before the end.
            let partial = std::mem::take(&mut s.utf8_carry);
            if !partial.is_empty()
                && let Push::Send(chunk) = s.out.push(id, now, &partial)
            {
                s.deliver(chunk, now);
            }
            s.flush(now);
            // Its final screen, at once (before the row says it exited: one is never without the other).
            if let Some(saver) = s.saver.clone() {
                saver.exited(s, now);
            }
            s.info.alive = false;
            s.info.exit_code = code;
            // Its last link stays (L13); its pid file is no longer read.
            if let Some(links) = &s.links {
                for l in links.linkers_now() {
                    l.untrack(id);
                }
                links.spy.ended(id);
                links.sent.ended(id);
                links.calls.ended(id);
                links.radar.ended(id);
                links.checks.ended(id, claude_agent::clock::now_ms());
                // M8: its hooks' asks close and its turn is Ended (a process that ended asks nothing).
                links.hooks.claude_ended(id);
                // Failed, if Kaava didn't end it (the phone companion plan, Task 3).
                // Not a plain shell's (one that ran Claude is still a shell: no Failed push).
                if !(s.info.program == Program::Shell && s.info.agent.is_none()) {
                    links.triggers.exit(id, code, claude_agent::clock::now_ms());
                    links.tabs.gone(id);
                }
                if let Some(u) = links.usage.get() {
                    u.ended(id);
                }
                links.isolation_ended(id);
                links.runs.ended(id);
            }
            if let (Some(store), Some(key)) = (&s.store, &s.info.key) {
                let key = key.clone();
                store.submit(move |db| log_failure("a session's exit", records::session_exited(db, &key, code)));
            }
            // Its profile's keys leave the redactor once its last screen and frame are sealed: the
            // state thread does its work in the order it was handed over, so this runs after them.
            if let Some(token) = s.redact.take() {
                match &s.store {
                    Some(store) => store.submit(move |_| crate::state::redact::global().release(token)),
                    None => crate::state::redact::global().release(token),
                }
            }
            // A message held for it will never be typed. One that waited on Claude Code's trust
            // dialog, for a tab that never linked, is cancelled: the user didn't trust the folder
            // (or closed the tab at the question), and it says so.
            if let Some(h) = s.held.take() {
                let linked = s.links.as_ref().and_then(|l| l.links.lock().unwrap().get(&id).map(|l| l.state)) == Some(kaava_ipc::LinkState::Linked);
                if h.trust_seen && !linked {
                    receipt(&h.sink, &h.id, id, kaava_ipc::ReceiptState::Cancelled, Some(kaava_ipc::ReceiptReason::TrustFolder));
                } else {
                    receipt(&h.sink, &h.id, id, kaava_ipc::ReceiptState::Skipped, Some(kaava_ipc::ReceiptReason::Ended));
                }
            }
            s.broadcast(Event::Exited(id, code, s.killed));
            // Dropping the senders ends every subscriber's channel: `Exited` is the last event.
            s.subscribers.clear();
            // Ends the writer thread once it has finished (or failed) what is already queued.
            s.input = None;
            let typed = s.typed.take().and_then(|_| s.shell_hub.clone());
            (std::mem::replace(&mut s.pty, Pty::Released), (s.shells.take(), typed))
        })
    };
    let (released, (shells, typed)) = match released {
        Some((r, (sh, c))) => (Some(r), (Some(sh), c)),
        None => (None, (None, None)),
    };
    // An agent typed in it: let go (outside `sessions`, as its following was).
    if let Some(hub) = typed.and_then(|w| w.upgrade()) {
        hub.release_typed(id, None);
    }
    // A shell tab's watch for a Claude started in it: told outside `sessions` (it may stop a watch,
    // whose thread may be waiting for `sessions` to adopt).
    if let Some(sh) = shells.flatten() {
        sh.shell_ended(id);
    }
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

/// The largest terminal a session may have: the engine's own limits (`engine::MAX_COLS` x
/// `MAX_ROWS`, 1000 x 500: an 8K screen of 8-pixel cells is 960 columns), so that the console and
/// the engine always agree on a session's size.
pub use crate::engine::{MAX_COLS, MAX_ROWS};

/// The size a client asks for (`spawn`, `resize`) as the session's terminal and console get it:
/// clamped to [`MAX_COLS`] x [`MAX_ROWS`], an empty one refused. A session's engine holds its
/// screen in memory (at 3 000 x 3 000, 412 MiB; at 65 535 x 65 535 the allocation fails, which
/// aborts the process and every session with it: no `catch_unwind` contains that), so no client
/// may choose more. The console gets the same size as the engine, so the two stay in step.
pub fn session_size(cols: u16, rows: u16) -> Result<(u16, u16)> {
    if cols == 0 || rows == 0 {
        bail!("bad size {cols}x{rows}: a terminal has at least one column and one row");
    }
    Ok((cols.min(MAX_COLS), rows.min(MAX_ROWS)))
}

/// Logs a state write that failed (on the state thread, where nobody waits for it): what it was
/// and the error, never a session's content.
fn log_failure(what: &str, r: Result<()>) {
    if let Err(e) = r {
        eprintln!("state.db: could not record {what}: {e:#}");
    }
}

/// A new stable key, for a session or a run: a UUID v4 (122 random bits), canonical: lowercase,
/// hyphenated.
pub fn new_key() -> String {
    uuid::Uuid::new_v4().hyphenated().to_string()
}

pub struct SessionManager {
    sessions: Sessions,
    /// Sends held output when it is due.
    timers: Arc<Timers>,
    /// Settles signals (see the module docs), and the connections they go to.
    signal_timers: Arc<SignalTimers>,
    watchers: Arc<Watchers>,
    /// Signalled (with `sessions`) whenever a session stops starting: it runs, or is removed.
    started: Condvar,
    /// Set by `kill_all` under the `sessions` lock; no session is added after that.
    stopping: AtomicBool,
    /// The conversations being resumed now.
    resuming: Resuming,
    next_id: AtomicU32,
    /// This manager's run: a UUID v4 of its own, made once. Sessions' state rows name the run that
    /// owned them, so the next run can tell which were live when this one ended.
    run_id: String,
    /// The state database, if there is one ([`Self::with_store`]).
    store: Option<Arc<Store>>,
    /// Saves sessions' screens into it.
    saver: Option<Arc<SaveTimers>>,
    /// Claude tabs' links to their conversations (Task 10).
    links: Arc<LinkHub>,
    /// Isolated sessions' repositories ([`Self::spawn_isolated`]), by root folded to lower case:
    /// those asked about the ignore rule this run, not answered yet; and those whose user said no
    /// (kept in the state database), never asked again.
    worktree_asked: Mutex<std::collections::HashSet<String>>,
    worktree_unignored: Mutex<std::collections::HashSet<String>>,
    scrollback_cap: usize,
    policy: HiddenPolicy,
    /// Clients' peeks of sessions' screens (the Spy plan, Task 6).
    peeks: Arc<PeekTimers>,
    /// Kaava Remote's views (crate::view).
    views: Arc<ViewTimers>,
    /// Isolate's latest plan per session (the radar plan, Task 7), and the plans' counter.
    isolate_plans: Mutex<HashMap<SessionId, IsolatePlanned>>,
    isolate_seq: std::sync::atomic::AtomicU64,
    /// Project binders (their plan, Task 4): told when a session starts or is removed.
    binders_hook: std::sync::OnceLock<Arc<dyn Fn() + Send + Sync>>,
    /// Kaava Remote is on, and the ids it wrote lately ([`Self::remote_input`]).
    phone_remote: AtomicBool,
    remote_ids: Mutex<crate::remote::Recent>,
    /// Tests: run between a composer check and its write, `sessions` locked (C1's race test).
    #[cfg(test)]
    between: Mutex<Option<BetweenHook>>,
}

impl Drop for SessionManager {
    fn drop(&mut self) {
        self.timers.stop();
        self.signal_timers.stop();
        self.peeks.stop();
        self.views.stop();
        // No new shell tab's Claude is adopted (and so linked) once the linkers stop.
        self.links.shells.stop();
        for l in self.links.linkers_now() {
            l.stop();
        }
        self.links.spy.stop();
        self.links.radar.stop();
        if let Some(u) = self.links.usage.get() {
            u.stop();
        }
        if let Some(saver) = &self.saver {
            saver.stop();
        }
    }
}

impl SessionManager {
    pub fn new(scrollback_cap: usize) -> Self {
        Self::with_policy(scrollback_cap, HiddenPolicy::default())
    }

    /// With hidden attachments streamed and held by `policy` instead of the default.
    pub fn with_policy(scrollback_cap: usize, policy: HiddenPolicy) -> Self {
        let sessions: Sessions = Arc::default();
        Self {
            signal_timers: Arc::new(SignalTimers::new(&sessions, false)),
            peeks: Arc::new(PeekTimers::new(&sessions, false)),
            views: Arc::new(ViewTimers::new(&sessions, false)),
            links: LinkHub::new(&sessions),
            watchers: Arc::default(),
            sessions,
            timers: Arc::new(Timers::new(false)),
            started: Condvar::new(),
            stopping: AtomicBool::new(false),
            resuming: Resuming::default(),
            next_id: AtomicU32::new(1),
            run_id: new_key(),
            store: None,
            saver: None,
            worktree_asked: Mutex::default(),
            worktree_unignored: Mutex::default(),
            scrollback_cap,
            policy,
            isolate_plans: Mutex::default(),
            isolate_seq: std::sync::atomic::AtomicU64::new(0),
            binders_hook: std::sync::OnceLock::new(),
            phone_remote: AtomicBool::new(false),
            remote_ids: Mutex::default(),
            #[cfg(test)]
            between: Mutex::default(),
        }
    }

    /// This manager's run id (see the field): a canonical lowercase UUID v4, different for every
    /// manager.
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Keeps sessions in `store` from now on (a row each, at spawn, exit and removal), and brings
    /// back the sessions it kept for their tabs: rows still live under an earlier run are lost
    /// sessions now, and each ended or lost session a tab names becomes a restored session here
    /// ([`SessionInfo::restored`]), with a new id, no process and no engine, listed only by
    /// [`Self::list_with_restored`]. Call it before the first spawn.
    pub fn with_store(mut self, store: Arc<Store>) -> Result<Self> {
        let run_id = self.run_id.clone();
        let (rows, lost, orphans, mode) = store.exec(move |db| {
            let (lost, orphans) = records::settle_earlier_runs(db, &run_id)?;
            Ok((records::restorable(db)?, lost, orphans, records::load_state(db, "")?.restore_mode))
        })?;
        self.saver = Some(Arc::new(SaveTimers::new(&self.sessions, Arc::clone(&store), mode == RestoreMode::TabsAndScreens)));
        *self.links.store.lock().unwrap() = Some(Arc::clone(&store));
        // The playbook runs kept (the controller plan, M2.2), every tab of theirs gone.
        self.links.runs.load(&store);
        // Missions kept (kaava-native's next stretch, Step 2): listed as they were.
        self.links.hooks.missions().load(&store);
        let last_links = store.exec(records::latest_links).unwrap_or_default();
        // Remote Control links kept sealed (the phone companion plan, CP13): an ended or lost tab still
        // offers "Open in Claude".
        let remote_links = store.exec(crate::remote_link::load_all).unwrap_or_default();
        // Isolated sessions' worktrees: the restored ones' (the others' rows are gone).
        let restored_keys: std::collections::HashSet<String> = rows.iter().map(|r| r.uuid.clone()).collect();
        let worktrees = store.exec(move |db| records::session_worktrees(db, |k| restored_keys.contains(k))).unwrap_or_default();
        *self.worktree_unignored.lock().unwrap() = store.exec(records::worktrees_unignored).unwrap_or_default().into_iter().collect();
        // The profile each restored tab started with (its Resume and its continued shell reuse it).
        let tab_profiles = store.exec(crate::state::profiles::session_profiles).unwrap_or_default();
        // The tabs started from a phone ("Started from phone (device)": the phone companion plan).
        let from_phone = store.exec(crate::phone_start::started_from_all).unwrap_or_default();
        if lost + orphans > 0 {
            eprintln!("state.db: {lost} sessions were running when the last supervisor ended; {orphans} ended sessions no tab showed were removed");
        }
        {
            let mut map = self.sessions.lock().unwrap();
            for r in rows {
                let id = self.next_id.fetch_add(1, Ordering::SeqCst);
                let agent = match &r.agent {
                    Some(name) => crate::agents::adapter(name),
                    None => crate::agents::for_program(r.program),
                };
                let label = agent.map_or("Shell", |a| a.label());
                // Its marker: its folder's own, while that is still the worktree it names (a resumed
                // tab in a worktree of the user's own git keeps its real branch: the binders plan,
                // Task 9); else Claude Code's naming.
                let worktree = worktrees.get(&r.uuid).map(|name| {
                    let here = r.cwd.as_deref().and_then(|c| crate::binders::worktrees::marker(std::path::Path::new(c)));
                    here.filter(|w| w.name == *name).unwrap_or_else(|| claude_agent::worktree::info(name))
                });
                let profile = tab_profiles.get(&r.uuid).cloned();
                let started_from = from_phone.get(&r.uuid).cloned().map(Box::new);
                let info = SessionInfo {
                    session_id: id,
                    title: format!("S{id:02} · {label}"),
                    program: r.program,
                    alive: false,
                    exit_code: r.exit_code,
                    cwd: r.cwd,
                    key: Some(r.uuid),
                    restored: Some(Restored {
                        saved_at: r.last_saved_at,
                        screen: if r.has_screen {
                            SavedScreen::Saved
                        } else if !r.save_screen {
                            SavedScreen::Off
                        } else if r.last_saved_at.is_some() {
                            SavedScreen::Expired
                        } else {
                            SavedScreen::None
                        },
                        lost: r.lost,
                    }),
                    save_screen: (!r.save_screen).then_some(false),
                    worktree,
                    held: None,
                    started_from,
                    profile,
                    agent: agent.and_then(crate::agents::wire_agent),
                };
                if let Some((conv, cwd)) = last_links.get(info.key.as_deref().unwrap_or_default()) {
                    let link = AgentLink { state: LinkState::Linked, conversation_id: Some(conv.clone()), cwd: cwd.clone() };
                    self.links.links.lock().unwrap().insert(id, link);
                }
                if let Some(url) = remote_links.get(info.key.as_deref().unwrap_or_default()) {
                    self.links.remote.restore(id, url.clone());
                }
                let mut s = Session::restored(info, r.cols, r.rows);
                s.ran_command = r.ran_command;
                s.store = Some(Arc::clone(&store));
                map.insert(id, s);
            }
        }
        self.store = Some(store);
        Ok(self)
    }

    /// Screens are saved only under the restore mode that restores them (D2): Tabs and screens.
    pub fn set_restore_mode(&self, mode: RestoreMode) {
        if let Some(saver) = &self.saver {
            let ids: Vec<SessionId> = self.sessions.lock().unwrap().keys().copied().collect();
            saver.set_on(mode == RestoreMode::TabsAndScreens, ids.into_iter());
        }
    }

    /// Session `id`'s screen saved, or never ("Don't save this tab's screen": its saved screen is
    /// deleted at once). The session says so (`SessionInfo::save_screen`).
    pub fn set_save_screen(&self, id: SessionId, on: bool) -> Result<()> {
        let key = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            s.info.save_screen = (!on).then_some(false);
            if let Some(r) = s.info.restored.as_mut()
                && !on
            {
                r.screen = SavedScreen::Off;
            }
            s.info.key.clone()
        };
        if let Some(saver) = &self.saver {
            saver.set_session(id, on);
        }
        if let (Some(store), Some(key)) = (&self.store, key) {
            store.submit(move |db| log_failure("a session's saving", records::set_save_screen(db, &key, on)));
        }
        Ok(())
    }

    /// Clears one session's saved screen (`Some(id)`), or every saved screen, title, command line
    /// and brief, and every key (`None`). Returns once it is done.
    pub fn clear_saved(&self, id: Option<SessionId>) -> Result<()> {
        let store = self.store.as_ref().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))?;
        match id {
            Some(id) => {
                let key = {
                    let mut map = self.sessions.lock().unwrap();
                    let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
                    if let Some(r) = s.info.restored.as_mut() {
                        r.screen = SavedScreen::Expired;
                    }
                    // An ended tab's Remote Control link goes with what was saved (a live one keeps
                    // what its screen shows now).
                    if !s.info.alive {
                        self.links.remote.forget(id);
                    }
                    s.info.key.clone().ok_or_else(|| anyhow!("session {id} has no key"))?
                };
                store.exec(move |db| crate::state::expiry::clear_session(db, &key))
            }
            None => {
                for s in self.sessions.lock().unwrap().values_mut() {
                    if let Some(r) = s.info.restored.as_mut() {
                        r.screen = SavedScreen::Expired;
                    }
                    if !s.info.alive {
                        self.links.remote.forget(s.info.session_id);
                    }
                }
                // The playbook runs end `cleared` (their rows go in the same pass).
                self.links.runs.cleared();
                store.exec(crate::state::expiry::clear_all)
            }
        }
    }

    /// Saves every session whose screen changed since its last save, now, and returns once they
    /// are written (a client's `flush`: Windows is ending the session). How many were.
    pub fn flush(&self) -> Result<usize> {
        match &self.saver {
            Some(saver) => saver.flush(&self.sessions),
            None => Ok(0),
        }
    }

    /// The saver's counters: (times its thread woke, screens taken). Tests, and gate E2.
    pub fn saver_counts(&self) -> (u64, u64) {
        self.saver.as_ref().map_or((0, 0), |s| {
            let st = s.state.lock().unwrap();
            (st.wakeups, st.saves)
        })
    }

    /// Timeline frames taken so far (tests, and gates V2 and V4).
    pub fn timeline_frames(&self) -> u64 {
        self.saver.as_ref().map_or(0, |s| s.state.lock().unwrap().frames)
    }

    // ---- The timeline's hub (the review cards plan, §2.5 and §4; timeline::hub) ----

    /// From now on, `hook` is told each turn end and each timeline frame stored (once; a second
    /// hook is ignored). Nothing without a state database.
    pub fn timeline_on(&self, hook: TimelineHook) {
        if let Some(saver) = &self.saver {
            let _ = saver.timeline_note.set(hook);
        }
    }

    /// The live sessions that keep a timeline now (their screen saved, their project keeping
    /// timelines for their kind of tab), with their worktree's root (from the git folder's files;
    /// no spawn).
    pub fn timeline_tabs(&self) -> Vec<timeline::hub::Tab> {
        let Some(saver) = &self.saver else { return Vec::new() };
        let ids: Vec<(SessionId, String, bool)> = {
            let sessions = self.sessions.lock().unwrap();
            let mut st = saver.state.lock().unwrap();
            sessions
                .values()
                .filter(|s| s.info.alive)
                .filter_map(|s| {
                    let id = s.info.session_id;
                    let key = s.info.key.clone()?;
                    let working = st.capture(id)?.working();
                    Some((id, key, working))
                })
                .collect()
        };
        ids.into_iter()
            .map(|(id, key, working)| {
                let root = self.review_facts(id).and_then(|f| f.folder()).and_then(|f| crate::repo::GitFiles::find(&f)).map(|g| g.root);
                timeline::hub::Tab { id, key, root, working }
            })
            .collect()
    }

    // ---- Peek (the Spy plan, Task 6; crate::peek) ----

    /// Starts `sink`'s peek of session `id` at `fps` (or re-paces it), and sends it the screen now.
    /// Refused past [`kaava_ipc::MAX_PEEKS`] for the connection, for an `fps` outside 1 to
    /// [`kaava_ipc::MAX_PEEK_FPS`], and for a session that has no screen (none, or a restored one).
    pub fn peek_start(&self, sink: peek::Sink, id: SessionId, fps: u8) -> Result<()> {
        let grid = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            let t = Instant::now();
            let (grid, copy) = s
                .with_engine("peek", |e| {
                    e.settle();
                    let c = Instant::now();
                    (timeline::frame::Grid::copy(e), c.elapsed())
                })
                .ok_or_else(|| anyhow!("session {id} has no screen to peek"))?;
            self.peeks.lock.lock().unwrap().record(t.elapsed());
            self.peeks.copy.lock().unwrap().record(copy);
            self.peeks.state.lock().unwrap().book.start(sink.clone(), id, fps, s.delivered, Instant::now()).map_err(|e| anyhow!("{e}"))?;
            s.peek = Some(Arc::clone(&self.peeks));
            grid
        };
        if sink.send(id, &grid) {
            self.peeks.frames.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Stops connection `conn`'s peek of session `id` (nothing if there is none).
    pub fn peek_stop(&self, conn: usize, id: SessionId) {
        let mut map = self.sessions.lock().unwrap();
        let (still, none) = {
            let mut st = self.peeks.state.lock().unwrap();
            (st.book.stop(conn, id), st.book.is_empty())
        };
        if !still && let Some(s) = map.get_mut(&id) {
            s.peek = None;
        }
        drop(map);
        if none {
            self.peeks.closed();
        }
    }

    /// Stops every peek of connection `conn` (it has closed).
    pub fn peek_forget(&self, conn: usize) {
        let mut map = self.sessions.lock().unwrap();
        let (free, none) = {
            let mut st = self.peeks.state.lock().unwrap();
            (st.book.forget(conn), st.book.is_empty())
        };
        for id in free {
            if let Some(s) = map.get_mut(&id) {
                s.peek = None;
            }
        }
        drop(map);
        if none {
            self.peeks.closed();
        }
    }

    /// How long each recent Peek frame held the session lock, in ns, oldest first (gate A8).
    pub fn peek_lock_times(&self) -> Vec<u64> {
        self.peeks.lock.lock().unwrap().times()
    }

    /// How long of each hold was the grid's copy, in ns, oldest first.
    pub fn peek_copy_times(&self) -> Vec<u64> {
        self.peeks.copy.lock().unwrap().times()
    }

    /// Peek frames sent so far (tests, and gate A8's counter).
    pub fn peek_frames(&self) -> u64 {
        self.peeks.frames.load(Ordering::Relaxed)
    }

    /// Peeks open, and how many have a deadline armed (tests: none armed while quiet or closed).
    pub fn peeks(&self) -> (usize, usize) {
        let st = self.peeks.state.lock().unwrap();
        (st.book.len(), st.book.armed())
    }

    /// Whether Peek's thread was ever started (tests: never, while no peek saw output).
    pub fn peek_thread_started(&self) -> bool {
        self.peeks.state.lock().unwrap().started
    }

    /// The folder a restored session ran in (`reopen` starts its new shell there).
    pub fn restored_cwd(&self, id: SessionId) -> Option<String> {
        let map = self.sessions.lock().unwrap();
        map.get(&id).filter(|s| s.info.restored.is_some()).and_then(|s| s.info.cwd.clone())
    }

    /// Continues the restored shell `id` under its saved screen (Task 8; D3; the persistence
    /// research §5.2), as Windows Terminal restores a pane: its engine rebuilt from the saved
    /// stream (`Engine::restore`), then the continue reset (`restore::continue_reset`) and the
    /// marker line, the raw ring seeded with the same bytes (so a client without snapshots replays
    /// the same screen), and a new shell (`spec`, `restored`: its console starts at the engine's
    /// cursor, `INHERIT_CURSOR`). The session keeps its id, its key and its tab; its later saves
    /// keep the old history, as Windows Terminal's buffer does. Without a saved screen it is a new
    /// shell in an empty terminal. Refused for a session that is not a restored shell.
    pub fn reopen(&self, id: SessionId, spec: SpawnSpec) -> Result<SessionInfo> {
        self.reopen_with(id, spec, crate::profiles::Launch::default())
    }

    /// [`Self::reopen`], with its launch profile again (the adapters plan, §2.4: a continued shell
    /// gets its profile again by id): `spec` built with it, `launch` its keys for the redactor.
    pub fn reopen_with(&self, id: SessionId, mut spec: SpawnSpec, launch: crate::profiles::Launch) -> Result<SessionInfo> {
        let store = self.store.as_ref().ok_or_else(|| anyhow!("nothing is saved: the state database is not open"))?;
        let (key, saved_at, size, save_screen, old_cwd, old_info) = {
            let map = self.sessions.lock().unwrap();
            let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            let r = s.info.restored.as_ref().ok_or_else(|| anyhow!("session {id} is not a restored session"))?;
            if s.info.program != Program::Shell || s.info.agent.is_some() {
                bail!("only a shell is continued; session {id} is not one");
            }
            if s.ran_command {
                bail!("session {id} ran its shell profile's own program: start a new tab with that profile instead");
            }
            (s.info.key.clone().ok_or_else(|| anyhow!("session {id} has no key"))?, r.saved_at.unwrap_or(0) as i64, s.restored_size, s.info.save_screen, s.info.cwd.clone(), s.info.clone())
        };
        let k = key.clone();
        let (snap, before) = store.exec(move |db| Ok((snapshots::load(db, &k).ok().flatten(), records::row_before(db, &k)?)))?;
        let snap = snap.filter(|s| crate::engine::snapshot::audit(&s.stream).is_ok());
        let (cols, rows) = session_size(snap.as_ref().map_or(size.0, |s| s.cols), snap.as_ref().map_or(size.1, |s| s.rows))?;
        (spec.cols, spec.rows) = (cols, rows);
        let mut seed = Vec::new();
        if let Some(s) = &snap {
            seed.extend_from_slice(&s.stream);
        }
        seed.extend_from_slice(&restore::continue_reset(snap.as_ref().is_some_and(|s| s.alt_screen)));
        if snap.is_some() {
            seed.extend_from_slice(&restore::marker(saved_at));
        }
        // Its folder is gone (the caller started it elsewhere): a line saying where it is.
        if let Some(old) = old_cwd.filter(|old| std::path::Path::new(old) != spec.cwd) {
            seed.extend_from_slice(&restore::folder_gone(&old, &spec.cwd.to_string_lossy()));
        }
        let mut engine = Engine::restore(cols, rows, &seed);
        engine.settle();
        // The new console starts at the engine's cursor, under the marker (INHERIT_CURSOR).
        let (row, col) = engine.cursor_report();
        spec.restored = Some((row as u16, col as u16));
        let cwd = spec.cwd.to_string_lossy().into_owned();
        let info = SessionInfo {
            session_id: id,
            title: format!("S{id:02} · Shell"),
            program: Program::Shell,
            alive: true,
            exit_code: None,
            cwd: Some(cwd.clone()),
            key: Some(key.clone()),
            restored: None,
            save_screen,
            worktree: None,
            held: None,
            profile: launch.profile.clone(), started_from: None, agent: None,
        };
        {
            let mut map = self.sessions.lock().unwrap();
            if self.stopping.load(Ordering::SeqCst) {
                bail!("supervisor is stopping");
            }
            if !map.get(&id).is_some_and(|s| s.info.restored.is_some()) {
                bail!("session {id} is not a restored session");
            }
            let mut session = Session::new(info.clone(), cols, rows, self.scrollback_cap);
            session.engine = Some(engine);
            session.scrollback.push(&seed);
            session.delivered = seed.len() as u64;
            session.policy = self.policy;
            session.watchers = Some(Arc::clone(&self.watchers));
            session.signal_timers = Some(Arc::clone(&self.signal_timers));
            session.store = self.store.clone();
            session.saver = self.saver.clone();
            session.redact = crate::state::redact::global().hold(&launch.keys);
            if let Some(saver) = &self.saver {
                // A continued shell keeps no timeline (shell timelines are opt-in, and not yet
                // looked up for a continued one).
                saver.added(id, save_screen != Some(false), false);
            }
            map.insert(id, session);
        }
        let (run, k) = (self.run_id.clone(), key.clone());
        store.submit(move |db| log_failure("a continued session", records::session_reopened(db, &k, &run, &cwd, cols, rows)));
        match self.start_process(id, info, &spec, false) {
            Ok(info) => {
                // A continued shell is a plain shell tab: Claude started in it is looked for too.
                self.watch_shell(id, &spec);
                Ok(info)
            }
            Err(e) => {
                // Its shell did not start: it stays the restored session it was, in memory and in
                // its row, so its tab still shows its screen and can be continued again.
                let mut s = Session::restored(old_info, size.0, size.1);
                s.store = self.store.clone();
                self.sessions.lock().unwrap().insert(id, s);
                self.binders_changed();
                if let Some(before) = before {
                    store.submit(move |db| log_failure("an undone continue", records::session_reopen_undone(db, &key, &before)));
                }
                Err(e)
            }
        }
    }

    /// Whether attaching to session `id` would first need its saved screen looked up on the state
    /// thread (a restored session not yet prepared: [`Self::prepare_restored`]). The server then
    /// prepares it off the runtime before it attaches.
    pub fn restored_frame_needed(&self, id: SessionId) -> bool {
        self.store.is_some() && self.sessions.lock().unwrap().get(&id).is_some_and(|s| s.info.restored.is_some() && s.engine.is_none() && !s.restored_ready)
    }

    /// Opens a restored session's saved screen for the attach about to be made (Task 8; the
    /// persistence research §3.6): the stored stream after `snapshot::audit`, the view-only reset,
    /// and Windows Terminal's marker line on a main-screen stream; or the notice for one that will
    /// not open (P6). The decrypted bytes live only until the attach's lane holds them. Nothing for a
    /// session that is not restored, or is prepared already. It waits for the state thread: the
    /// server runs it off the async runtime ([`Self::restored_frame_needed`]).
    pub fn prepare_restored(&self, id: SessionId) {
        let Some(store) = &self.store else { return };
        let (key, saved_at, (cols, rows)) = {
            let map = self.sessions.lock().unwrap();
            let Some(s) = map.get(&id) else { return };
            let (Some(r), Some(key)) = (s.info.restored.as_ref(), s.info.key.clone()) else { return };
            if s.engine.is_some() || s.restored_ready {
                return;
            }
            (key, r.saved_at.unwrap_or(0) as i64, s.restored_size)
        };
        let loaded = store.exec(move |db| Ok(snapshots::load(db, &key)));
        let opened = match loaded {
            Ok(Ok(Some(snap))) => Some(match restore::view(&snap, saved_at) {
                Ok(view) => (view, (snap.cols, snap.rows), SavedScreen::Saved),
                Err(notice) => (restore::notice(notice), (cols, rows), SavedScreen::Damaged),
            }),
            Ok(Ok(None)) | Err(_) => None,
            Ok(Err(snapshots::LoadError::Open(OpenError::Unreadable))) => Some((restore::notice(restore::UNREADABLE), (cols, rows), SavedScreen::Unreadable)),
            Ok(Err(_)) => Some((restore::notice(restore::DAMAGED), (cols, rows), SavedScreen::Damaged)),
        };
        let mut map = self.sessions.lock().unwrap();
        let Some(s) = map.get_mut(&id) else { return };
        s.restored_ready = true;
        if let Some((body, size, screen)) = opened {
            let mut frame = Vec::with_capacity(FRAME_HEADER + body.len());
            frame.extend_from_slice(&id.to_le_bytes());
            frame.extend_from_slice(&body);
            if let Some(r) = s.info.restored.as_mut() {
                r.screen = screen;
            }
            s.restored_frame = Some((frame, size.0, size.1));
        }
    }

    /// The state database sessions are kept in, if any.
    pub fn store(&self) -> Option<&Arc<Store>> {
        self.store.as_ref()
    }

    /// Waits up to `limit` for every session's program to have exited and its exit to be
    /// recorded (after [`Self::kill_all`], before the state database is closed). Whether they all
    /// had.
    pub fn wait_released(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if self.sessions.lock().unwrap().values().all(|s| matches!(s.pty, Pty::Released)) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Refused ("supervisor is stopping") once [`Self::kill_all`] has started, and for an empty
    /// size; a larger one than [`MAX_COLS`] x [`MAX_ROWS`] is clamped ([`session_size`]). The
    /// session gets a stable key ([`SessionInfo::key`]), new and random.
    pub fn spawn(&self, program: Program, spec: SpawnSpec) -> Result<SessionInfo> {
        self.spawn_linked(program, spec, None, None, None, crate::profiles::Launch::default())
    }

    /// [`Self::spawn`] with a launch profile (the adapters plan, Task B3): `spec` built with it
    /// (`programs::spawn_spec_profiled`), `launch` naming it for the tab and holding its keys for
    /// the redactor while the tab runs.
    pub fn spawn_with(&self, program: Program, spec: SpawnSpec, launch: crate::profiles::Launch) -> Result<SessionInfo> {
        self.spawn_linked(program, spec, None, None, None, launch)
    }

    /// A shell tab that runs a shell profile's command (`spec` from `programs::command_spec_profiled`;
    /// `kaava_ipc::shell`): a shell tab, named for its program (`S03 · cmd`), whose row says it ran
    /// a command ([`records::SHELL_COMMAND`]) so that it is never continued as PowerShell.
    pub fn spawn_command(&self, spec: SpawnSpec, launch: crate::profiles::Launch) -> Result<SessionInfo> {
        let label = crate::programs::command_label(&spec.program);
        let mut info = self.spawn_with(Program::Shell, spec, launch)?;
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&info.session_id) {
            s.ran_command = true;
            s.info.title = format!("S{:02} · {label}", info.session_id);
            info.title = s.info.title.clone();
        }
        if let (Some(store), Some(key)) = (&self.store, info.key.clone()) {
            store.submit(move |db| log_failure("a shell command's tab", records::session_agent(db, &key, records::SHELL_COMMAND)));
        }
        Ok(info)
    }

    /// The profile a new tab starts with: `choice` (an id, or "Your environment"), else its
    /// project's default for `cwd`.
    pub fn choose_profile(&self, choice: Option<&str>, cwd: Option<&str>) -> Result<Option<kaava_ipc::Profile>> {
        crate::profiles::choose(self.store.as_ref(), choice, cwd)
    }

    /// The model and effort a new Claude tab in folder `cwd` gets from its project's setting, as
    /// environment variables for the shared merge (`project_model::apply`, over its profile's).
    pub fn project_model_vars(&self, cwd: Option<&str>) -> Vec<(&'static str, String)> {
        crate::project_model::vars(self.store.as_ref(), cwd)
    }

    /// Tab `id` was started (or resumed) from a phone (`phone_start.rs`): kept on its info from now
    /// on, so every list says so. Its info, or `None` if it is gone.
    pub fn set_started_from(&self, id: SessionId, from: kaava_ipc::StartedFrom) -> Option<SessionInfo> {
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id)?;
        s.info.started_from = Some(Box::new(from));
        Some(s.info.clone())
    }

    /// The key store, for a spawn's keys.
    pub fn secrets(&self) -> crate::profiles::StoreSecrets {
        crate::profiles::StoreSecrets(self.store.clone())
    }

    /// The profile session `id` started with, as it is now: `Ok(None)` for "Your environment";
    /// `Err` with its name if it has been deleted since (AP7: never resumed without it).
    pub fn tab_profile(&self, id: SessionId) -> Result<Option<kaava_ipc::Profile>, String> {
        let named = self.sessions.lock().unwrap().get(&id).and_then(|s| s.info.profile.clone());
        match named {
            None => Ok(None),
            Some(t) => crate::profiles::by_id(self.store.as_ref(), &t.id).map(Some).ok_or(t.name),
        }
    }

    /// How many live tabs started with each profile, by id (`used_by`).
    pub fn profile_use(&self) -> HashMap<String, u32> {
        let mut used = HashMap::new();
        for s in self.sessions.lock().unwrap().values().filter(|s| s.info.alive) {
            if let Some(p) = &s.info.profile {
                *used.entry(p.id.clone()).or_insert(0) += 1;
            }
        }
        used
    }

    /// "New isolated session" (`agents/claude/worktree.rs`): a Claude tab started as
    /// `claude --worktree <name>` in the folder `spec.cwd` (a Claude tab's spec, otherwise exactly
    /// a new Claude tab's), its worktree named for its id and the user's `words`, or refused with
    /// the reason. Also the repository's root when the user is to be asked about the ignore rule:
    /// its `.gitignore` does not cover Claude Code's worktrees, and its user has not said no.
    pub fn spawn_isolated(&self, spec: SpawnSpec, words: &str) -> Result<(SessionInfo, Option<String>)> {
        self.spawn_isolated_with(spec, words, crate::profiles::Launch::default())
    }

    /// [`Self::spawn_isolated`] with a launch profile, as [`Self::spawn_with`].
    pub fn spawn_isolated_with(&self, spec: SpawnSpec, words: &str, launch: crate::profiles::Launch) -> Result<(SessionInfo, Option<String>)> {
        let root = claude_agent::worktree::repo_root(&spec.cwd);
        let info = self.spawn_linked(Program::Claude, spec, None, Some(Isolation::For(None, words)), None, launch)?;
        Ok((info, self.ignore_ask(root)))
    }

    /// The repository to ask about the ignore rule after an isolated session started at `root`: its
    /// `.gitignore` doesn't cover Claude Code's worktrees and its user hasn't said no (then asked).
    fn ignore_ask(&self, root: Option<std::path::PathBuf>) -> Option<String> {
        root.filter(|r| !claude_agent::worktree::ignored(r)).map(|r| r.to_string_lossy().into_owned()).filter(|r| {
            let key = r.to_lowercase();
            let declined = self.worktree_unignored.lock().unwrap().contains(&key);
            if !declined {
                self.worktree_asked.lock().unwrap().insert(key);
            }
            !declined
        })
    }

    /// Whether the user said no to the ignore rule for the repository at `root`: Kaava's own status
    /// (the repo watcher, `repo/`) then leaves Claude Code's worktrees out (`worktree::hides`).
    pub fn worktrees_unignored(&self, root: &std::path::Path) -> bool {
        let key = crate::repo::fold(root);
        self.worktree_unignored.lock().unwrap().iter().any(|k| crate::repo::fold(std::path::Path::new(k)) == key)
    }

    /// The user's answer about the repository at `path`, one Kaava asked about this run: `add` puts
    /// `.claude/worktrees/` in its `.gitignore`; a no is kept (in the state database), and it is
    /// never asked again. Kaava writes nothing in a repository it did not ask about.
    pub fn answer_ignore(&self, path: &str, add: bool) -> Result<()> {
        let key = path.to_lowercase();
        if !self.worktree_asked.lock().unwrap().remove(&key) {
            bail!("no question about {path}'s .gitignore is open");
        }
        if add {
            return claude_agent::worktree::add_ignore(std::path::Path::new(path)).map_err(|e| anyhow!("cannot add .claude/worktrees/ to {path}'s .gitignore: {e}"));
        }
        self.worktree_unignored.lock().unwrap().insert(key.clone());
        if let Some(store) = &self.store {
            store.submit(move |db| log_failure("a no to the ignore rule", records::worktrees_unignored_add(db, &key)));
        }
        Ok(())
    }

    /// A playbook run's isolated step (the controller plan, MC15): as [`Self::spawn_isolated_with`],
    /// its worktree named from `base` (`kaava-r<NN>-<step>`, made free with `-2`, `-3`…), the flag
    /// `worktree.rs` builds and nothing else. Also the ignore-rule question's repository.
    pub fn spawn_isolated_named(&self, spec: SpawnSpec, base: &str, launch: crate::profiles::Launch) -> Result<(SessionInfo, Option<String>)> {
        let root = claude_agent::worktree::repo_root(&spec.cwd);
        let info = self.spawn_linked(Program::Claude, spec, None, Some(Isolation::Named(base)), None, launch)?;
        Ok((info, self.ignore_ask(root)))
    }

    /// As [`Self::spawn`]; a Claude tab whose conversation is `known` (a Resume) is linked to it from
    /// the start (L7); `isolate` (the user's words): an isolated session ([`Self::spawn_isolated`]),
    /// its worktree named for this session, or for the session given (Isolate's: the radar plan, Task 7).
    /// `found`: the worktree marker of a tab that starts in a linked worktree (a Resume: the binders
    /// plan, Task 9), kept as an isolated session's is.
    fn spawn_linked(
        &self,
        program: Program,
        spec: SpawnSpec,
        known: Option<(String, Option<String>)>,
        isolate: Option<Isolation<'_>>,
        found: Option<kaava_ipc::Worktree>,
        launch: crate::profiles::Launch,
    ) -> Result<SessionInfo> {
        self.spawn_linked_as(crate::agents::for_program(program), program, spec, known, isolate, found, launch)
    }

    /// A new tab running `agent` (the adapters plan, §4 `spawn_agent`), started from `spec`
    /// (`programs::agent_spec_profiled`: its program, no argument), with `launch`'s profile. A
    /// non-Claude agent's tab is `program: shell` with its `agent` named (AP14).
    pub fn spawn_agent(&self, agent: &'static dyn crate::agents::Adapter, spec: SpawnSpec, launch: crate::profiles::Launch) -> Result<SessionInfo> {
        self.spawn_linked_as(Some(agent), agent.program(), spec, None, None, None, launch)
    }

    /// [`Self::spawn_linked`] for a tab of `agent` (`None`: a shell), whose wire program is
    /// `program`.
    #[allow(clippy::too_many_arguments)]
    fn spawn_linked_as(
        &self,
        agent: Option<&'static dyn crate::agents::Adapter>,
        program: Program,
        mut spec: SpawnSpec,
        known: Option<(String, Option<String>)>,
        isolate: Option<Isolation<'_>>,
        found: Option<kaava_ipc::Worktree>,
        launch: crate::profiles::Launch,
    ) -> Result<SessionInfo> {
        // A program this build doesn't know (a newer client's word, read as `Unknown`) is never
        // started as a guess: a shell would run in its place. An agent CLI beside Claude comes
        // through `spawn_agent`, as `Program::Shell` with its adapter (AP14), never as a program.
        if program == Program::Unknown {
            bail!("unknown program: this supervisor starts claude or shell (another agent CLI through spawn_agent)");
        }
        (spec.cols, spec.rows) = session_size(spec.cols, spec.rows)?;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        // An isolated session: its worktree checked and named for this id, and the one flag Kaava
        // adds (worktree.rs `args`, exactly `--worktree <name>`).
        let worktree = match isolate {
            Some(how) => {
                let plan = match how {
                    Isolation::For(named, words) => claude_agent::worktree::plan(&spec.cwd, named.unwrap_or(id), words, spec.env.as_ref()),
                    Isolation::Named(base) => claude_agent::worktree::plan_named(&spec.cwd, base, spec.env.as_ref()),
                }
                .map_err(|r| anyhow!("{r}"))?;
                spec.args = agent.and_then(|a| a.isolate_args(&plan.name)).ok_or_else(|| anyhow!("not isolated: this agent has no worktree flag of its own"))?;
                Some(claude_agent::worktree::info(&plan.name))
            }
            None => found,
        };
        let label = agent.map_or("Shell", |a| a.label());
        // The folder as resolved (`programs::spawn_spec`: the one asked for, or the profile folder).
        let cwd = Some(spec.cwd.to_string_lossy().into_owned());
        // Its stable key (`SessionInfo::key`): random, so neither the counter nor the run repeats it.
        let key = Some(new_key());
        // Whether its screen is saved: its project's default (P5), on without a state database.
        // And whether it keeps a timeline: its project's default for its kind of tab (agent tabs
        // on, shell tabs off: RV10).
        let (screen, keeps) = match &self.store {
            Some(store) => {
                let cwd = spec.cwd.to_string_lossy().into_owned();
                store.exec(move |db| Ok((records::project_saves(db, &cwd)?, timeline::store::project_keeps(db, &cwd, program)?))).unwrap_or((true, program == Program::Claude))
            }
            None => (true, false),
        };
        let info = SessionInfo { session_id: id, title: format!("S{id:02} · {label}"), program, alive: true, exit_code: None, cwd, key, restored: None, save_screen: None, worktree: worktree.clone(), held: None, profile: launch.profile.clone(), started_from: None, agent: agent.and_then(crate::agents::wire_agent) };
        {
            let mut map = self.sessions.lock().unwrap();
            // Checked under the lock `kill_all` sets it with, so `kill_all` sees every session
            // added here.
            if self.stopping.load(Ordering::SeqCst) {
                bail!("supervisor is stopping");
            }
            // Registered before the PTY starts so the very first output byte has somewhere to go.
            let mut session = Session::new(info.clone(), spec.cols, spec.rows, self.scrollback_cap);
            session.policy = self.policy;
            session.watchers = Some(Arc::clone(&self.watchers));
            session.signal_timers = Some(Arc::clone(&self.signal_timers));
            session.store = self.store.clone();
            session.saver = self.saver.clone();
            // Its profile's keys, held from before its first byte until its last save (AP11).
            session.redact = crate::state::redact::global().hold(&launch.keys);
            if let Some(saver) = &self.saver {
                saver.added(id, screen, keeps);
            }
            if !screen {
                session.info.save_screen = Some(false);
            }
            map.insert(id, session);
        }
        // Its row, handed over before the process starts: the state thread does work in order, so
        // its exit can never be recorded before it.
        if let (Some(store), Some(key)) = (&self.store, &info.key) {
            let new = records::NewSession {
                uuid: key.clone(),
                run_id: self.run_id.clone(),
                program,
                cwd: spec.cwd.to_string_lossy().into_owned(),
                cols: spec.cols,
                rows: spec.rows,
                cmdline: std::iter::once(spec.program.to_string_lossy().into_owned()).chain(spec.args.iter().cloned()).collect::<Vec<_>>().join(" "),
            };
            store.submit(move |db| log_failure("a new session", records::session_spawned(db, &new)));
            if let Some(p) = launch.profile.clone() {
                let key = key.clone();
                store.submit(move |db| log_failure("a tab's profile", crate::state::profiles::session_profile(db, &key, &p.id, &p.name)));
            }
            if let Some(w) = worktree {
                let key = key.clone();
                store.submit(move |db| log_failure("an isolated session's worktree", records::session_worktree(db, &key, &w.name)));
            }
            // A non-Claude agent's row names its agent (its tab comes back as that agent's).
            if let Some(name) = info.agent.clone() {
                let key = key.clone();
                store.submit(move |db| log_failure("a tab's agent", records::session_agent(db, &key, &name)));
            }
        }

        let info = self.start_process(id, info, &spec, true)?;
        if let Some(agent) = agent.filter(|a| a.caps().link) {
            self.follow_link(agent, id, &spec, known);
            self.record_spawn_git(&info, &spec);
        } else if program == Program::Shell && agent.is_none() {
            self.watch_shell(id, &spec);
        }
        Ok(info)
    }

    /// A Claude tab's `HEAD` and branch at its start (Task 12), stored in its row: the brief's git
    /// part, and the review's base before any Approve (RV4). Read from the git folder's files
    /// ([`crate::repo::GitFiles`], as Approve reads `HEAD`: no git process, so the spawn is not
    /// slower) and handed to the state thread before the spawn returns, so every later read of the
    /// row has them. They were read by git on a thread after the spawn: a review asked for in
    /// those moments found no base, said "no commit to count from", and its cached copy (keyed on
    /// nothing that changes then) kept saying so while the card was open.
    fn record_spawn_git(&self, info: &SessionInfo, spec: &SpawnSpec) {
        let (Some(store), Some(key)) = (self.store.as_ref(), info.key.clone()) else { return };
        let Some(files) = crate::repo::GitFiles::find(&spec.cwd) else { return };
        let (head, branch) = (files.head(), files.branch());
        if head.is_some() || branch.is_some() {
            store.submit(move |db| log_failure("a tab's git at its start", records::session_spawn_git(db, &key, head.as_deref(), branch.as_deref())));
        }
    }

    /// Session `id`'s recovery brief (Task 12; C§7): its transcript's part, kept sealed and rebuilt
    /// only when the transcript has grown, and git's part, read now. One brief at a time, below
    /// normal priority. Read-only: the transcript and the repository are never written.
    /// Studio's Describe: the newest `kaava-playbook` block Claude tab `id`'s conversation holds
    /// from `after` on (`playbooks::describe`), read-only from the end of its transcript; `None`
    /// for none yet, a tab not linked, or not a Claude tab.
    pub fn playbook_reply(&self, id: SessionId, after: u64) -> Result<Option<(String, u64)>> {
        self.block_reply(id, after, crate::playbooks::describe::FENCE)
    }

    /// [`Self::playbook_reply`] for blocks that open with `fence` (Team Builder's `kaava-team`).
    pub fn block_reply(&self, id: SessionId, after: u64, fence: &str) -> Result<Option<(String, u64)>> {
        use crate::agents::transcript;
        let _low = BelowNormal::enter();
        let (conv, link_cwd, start) = self.resume_facts(id);
        let program = self.sessions.lock().unwrap().get(&id).map(|s| s.info.program).ok_or_else(|| anyhow!("no session {id}"))?;
        if program != Program::Claude {
            return Ok(None);
        }
        let agent = crate::agents::for_program(program);
        let found = conv.as_deref().zip(agent.and_then(|a| a.home(None).map(|h| (a, h)))).and_then(|(c, (a, dir))| a.transcript(&dir, c, link_cwd.as_deref().or(start.as_deref())));
        let Some(path) = found else { return Ok(None) };
        let w = transcript::tail(&path, crate::playbooks::describe::MAX_BACK)?;
        Ok(crate::playbooks::describe::newest_block_of(&w, conv.as_deref().unwrap_or_default(), after, fence))
    }

    /// [`kaava_ipc::ClientMsg::SpawnFacts`] (Smart mode's drill-down, the Chief of Staff plan,
    /// Part S): the Agent calls of session `id`'s transcript and its subagents' (a team lead's own),
    /// read once now and never watched. Found as `block_reply` finds the transcript.
    pub fn spawn_facts(&self, id: SessionId) -> kaava_ipc::ServerMsg {
        let _low = BelowNormal::enter();
        let none = kaava_ipc::ServerMsg::SpawnFacts { session_id: id, spawns: vec![], more: 0, found: false };
        let (conv, link_cwd, start) = self.resume_facts(id);
        let Some(program) = self.sessions.lock().unwrap().get(&id).map(|s| s.info.program) else { return none };
        if program != Program::Claude {
            return none;
        }
        let agent = crate::agents::for_program(program);
        let found = conv.as_deref().zip(agent.and_then(|a| a.home(None).map(|h| (a, h)))).and_then(|(c, (a, dir))| a.transcript(&dir, c, link_cwd.as_deref().or(start.as_deref())));
        let Some(path) = found else { return none };
        let r = crate::agents::claude::spawns::read(&path);
        kaava_ipc::ServerMsg::SpawnFacts { session_id: id, spawns: r.spawns, more: r.more, found: true }
    }

    pub fn brief(&self, id: SessionId) -> Result<kaava_ipc::Brief> {
        use crate::agents::{claude::brief, transcript};
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let _low = BelowNormal::enter();
        let (conv, link_cwd, start) = self.resume_facts(id);
        let (key, program) = self.sessions.lock().unwrap().get(&id).map(|s| (s.info.key.clone(), s.info.program)).ok_or_else(|| anyhow!("no session {id}"))?;
        // Its transcript, by its agent (the adapters plan, Task A2): none for a shell.
        let agent = crate::agents::for_program(program);
        let found = conv.as_deref().zip(agent.and_then(|a| a.home(None).map(|h| (a, h)))).and_then(|(c, (a, dir))| a.transcript(&dir, c, link_cwd.as_deref().or(start.as_deref())));
        let mut b = match found {
            Some(path) => {
                let len = std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(-1);
                let kept = match (&self.store, &key) {
                    (Some(store), Some(k)) => {
                        let k = k.clone();
                        store.exec(move |db| records::brief_kept(db, &k)).ok().flatten()
                    }
                    _ => None,
                };
                match kept.filter(|(_, at)| *at == len).and_then(|(plain, _)| serde_json::from_slice::<kaava_ipc::Brief>(&plain).ok()) {
                    Some(b) => b,
                    None => {
                        let w = transcript::tail(&path, transcript::MAX_BACK)?;
                        let b = self.masked_brief(id, brief::build(&w, conv.as_deref().unwrap_or_default()));
                        if let (Some(store), Some(k)) = (&self.store, key.clone()) {
                            let (plain, at) = (serde_json::to_vec(&b)?, path.to_string_lossy().into_owned());
                            store.submit(move |db| log_failure("a brief", records::brief_keep(db, &k, &plain, &at, w.len as i64)));
                        }
                        b
                    }
                }
            }
            None => kaava_ipc::Brief { conversation_id: conv.clone(), saved: false, ..Default::default() },
        };
        // Git's part, now: from the folder the session last ran in.
        let repo = link_cwd.or(start).map(std::path::PathBuf::from).filter(|p| p.is_dir());
        if let Some(repo) = repo {
            let (then_head, branch_then) = match (&self.store, key) {
                (Some(store), Some(k)) => store.exec(move |db| records::session_spawn_git_of(db, &k)).unwrap_or((None, None)),
                _ => (None, None),
            };
            let base = b.git_base.clone().or(then_head);
            let (_, branch_now) = crate::git::head_and_branch(&repo);
            let read = |call: crate::git::Call, max: usize| crate::git::read(&repo, &call).map(|mut l| {
                l.truncate(max);
                l
            });
            let log = base.as_ref().and_then(|base| read(crate::git::Call::Log { base: base.clone(), max: 20 }, 20)).unwrap_or_default();
            let diff_stat = base.as_ref().and_then(|base| read(crate::git::Call::DiffStat { base: base.clone() }, 60)).unwrap_or_default();
            let status = read(crate::git::Call::Status, 50).unwrap_or_default();
            if branch_then.is_some() || branch_now.is_some() || !status.is_empty() {
                b.git = Some(kaava_ipc::GitBrief { branch_then, branch_now, log, diff_stat, status });
            }
        }
        Ok(b)
    }

    /// `b` with every key masked that a live tab holds and that session `id`'s own profile names
    /// (unsealed again for it: an ended tab's keys are no longer held), before it is kept or sent
    /// (AP11: a key the agent printed into its transcript never reaches Kaava's brief).
    fn masked_brief(&self, id: SessionId, b: kaava_ipc::Brief) -> kaava_ipc::Brief {
        let own = match self.tab_profile(id) {
            Ok(Some(p)) => crate::profiles::keys_of(self.store.as_ref(), &p),
            _ => Vec::new(),
        };
        let Ok(plain) = serde_json::to_vec(&b) else { return b };
        match crate::state::redact::global().scrub_with(&plain, &own) {
            std::borrow::Cow::Borrowed(_) => b,
            std::borrow::Cow::Owned(masked) => serde_json::from_slice(&masked).unwrap_or(b),
        }
    }

    /// `v` with every secret known here masked, as [`Self::masked_brief`]; `None` rather than unmasked.
    pub(crate) fn masked<V: serde::Serialize + serde::de::DeserializeOwned>(&self, id: SessionId, v: V) -> Option<V> {
        let own = match self.tab_profile(id) {
            Ok(Some(p)) => crate::profiles::keys_of(self.store.as_ref(), &p),
            _ => Vec::new(),
        };
        let plain = serde_json::to_vec(&v).ok()?;
        match crate::state::redact::global().scrub_with(&plain, &own) {
            std::borrow::Cow::Borrowed(_) => Some(v),
            std::borrow::Cow::Owned(masked) => serde_json::from_slice(&masked).ok(),
        }
    }

    /// Whether session `id`'s conversation may be resumed (Task 11): `resume_ready` or
    /// `resume_refused`. Reads Claude's folder; waits for nothing else.
    pub fn resume_check(&self, id: SessionId) -> kaava_ipc::ServerMsg {
        let (conv, link_cwd, start) = self.resume_facts(id);
        let profile = self.tab_profile(id);
        match self.checked(id, kaava_ipc::ResumeMode::Resume, conv.as_deref(), link_cwd.as_deref(), start.as_deref(), profile.as_ref().ok().and_then(Option::as_ref)) {
            // Its profile is gone: the user picks another (AP7), never silently none. The conversation may
            // be in a folder only that profile named.
            r if profile.is_err() && r.as_ref().map_or_else(|r| no_transcript(r), |_| true) => kaava_ipc::ServerMsg::ResumeRefused { session_id: id, reason: kaava_ipc::ResumeRefusal::ProfileGone, live_session: None, folder: None },
            Ok(folder) => kaava_ipc::ServerMsg::ResumeReady { session_id: id, start_folder: start.as_deref() == Some(folder.as_str()), folder },
            Err(refused) => *refused,
        }
    }

    /// Resumes session `id`'s conversation in a fresh Claude tab (Task 11, D13): the checks again
    /// (a writer may have started since the check), then `claude` with exactly
    /// `resume::args(mode, id)`, in the checked folder (or the tab's start folder `folder`, when
    /// its own is gone), the user's own environment, the old tab's size. `resumed`, or why not.
    /// `profile`: the user's choice instead of the tab's own profile (after `profile_gone`); absent,
    /// the tab's own (AP7: Resume and Fork reuse it).
    /// `conversation`: the one picked in Kaava's picker instead of the tab's own link (the resume-ux
    /// lane): the same checks, with the tab's start folder for its folder (no link's).
    pub fn resume_agent(&self, id: SessionId, mode: kaava_ipc::ResumeMode, folder: Option<String>, profile: Option<String>, conversation: Option<String>) -> Result<kaava_ipc::ServerMsg> {
        use kaava_ipc::{ResumeMode, ResumeRefusal, ServerMsg};
        // The picker lists Claude's conversations: a pick resumes in Claude only.
        if conversation.is_some() && self.resumer(id).program() != Program::Claude {
            bail!("a picked conversation is Claude's: session {id} does not run Claude");
        }
        let (conv, link_cwd, start) = match conversation {
            Some(picked) => (Some(picked), None, self.resume_facts(id).2),
            None => self.resume_facts(id),
        };
        let gone = || ServerMsg::ResumeRefused { session_id: id, reason: ResumeRefusal::ProfileGone, live_session: None, folder: None };
        // The profile first: it may name the folder the conversation is in.
        let chosen = match profile.as_deref() {
            Some(choice) => Some(self.choose_profile(Some(choice), None)?),
            None => self.tab_profile(id).ok(),
        };
        // From the check to the new tab's link: another Resume of it at once sees that tab.
        let _one = self.resuming.turn(conv.as_deref().filter(|_| mode == ResumeMode::Resume));
        let folder = match self.checked(id, mode, conv.as_deref(), link_cwd.as_deref(), start.as_deref(), chosen.as_ref().and_then(Option::as_ref)) {
            Ok(f) => f,
            Err(r) if chosen.is_none() && no_transcript(&r) => return Ok(gone()),
            // Its folder is gone: the tab's own start folder, if that is what the user chose.
            Err(r) if matches!(*r, ServerMsg::ResumeRefused { reason: ResumeRefusal::FolderMissing, .. }) && folder.is_some() && folder == start && folder.as_deref().is_some_and(|f| std::path::Path::new(f).is_dir()) => folder.unwrap(),
            Err(refused) => return Ok(*refused),
        };
        let (key, (cols, rows)) = {
            let map = self.sessions.lock().unwrap();
            let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            (s.info.key.clone(), s.restored_size)
        };
        let Some(chosen) = chosen else { return Ok(gone()) };
        let agent = self.resumer(id);
        let args = agent.resume_args(resume_mode(mode), conv.as_deref().unwrap_or_default()).ok_or_else(|| anyhow!("{} resumes no conversation", agent.label()))?;
        // Its worktree marker, from the folder's own files: a resumed isolated session is in its
        // worktree from the start (the binders plan, Task 9), whatever the old tab carried.
        let found = crate::binders::worktrees::marker(std::path::Path::new(&folder));
        // Claude's exactly as before the seam; another agent's from its own `resolve` (the same rule).
        let (spec, keys) = match agent.program() {
            Program::Claude => crate::programs::resume_spec_profiled(folder.clone(), cols, rows, args, chosen.as_ref(), &self.secrets()),
            _ => crate::programs::agent_resume_spec_profiled(agent, folder.clone(), cols, rows, args, chosen.as_ref(), &self.secrets()),
        }
        .map_err(|e| anyhow!(e))?;
        let known = (mode == ResumeMode::Resume).then(|| (conv.clone().unwrap_or_default(), Some(folder)));
        let session = self.spawn_linked_as(Some(agent), agent.program(), spec, known, None, found, crate::profiles::Launch::new(chosen.as_ref(), keys))?;
        if let (Some(store), Some(new), Some(from)) = (&self.store, session.key.clone(), key) {
            store.submit(move |db| log_failure("a resumed tab", records::session_resumed_from(db, &new, &from)));
        }
        Ok(ServerMsg::Resumed { from: id, session })
    }

    /// Project folder `cwd`'s Claude conversations for Kaava's picker (the resume-ux lane): read
    /// only at each transcript's two ends (`claude_agent::conversations`), newest first. None when
    /// there is no Claude folder to read (a test's real one).
    pub fn conversations(&self, cwd: &str) -> Vec<kaava_ipc::Conversation> {
        let claude = crate::agents::ADAPTERS.iter().copied().find(|a| a.program() == Program::Claude).expect("Claude's adapter");
        let profile = self.choose_profile(None, Some(cwd)).ok().flatten();
        match home_with(claude, profile.as_ref()) {
            Some(home) => claude_agent::conversations::list(&home, cwd, kaava_ipc::MAX_CONVERSATIONS),
            None => Vec::new(),
        }
    }

    /// Resumes conversation `conv` of folder `cwd` in a new Claude tab (the picker, in a project
    /// with no tab to resume from): Phase 1's checks with `cwd` as the start folder, then exactly
    /// `resume::args(mode, conv)` in the checked folder, the project's launch profile, `cols` ×
    /// `rows`. `spawned` (linked from the start for a Resume), or `resume_refused` with session 0.
    pub fn resume_in(&self, cwd: String, conv: String, mode: kaava_ipc::ResumeMode, cols: u16, rows: u16, agent: Option<&str>) -> Result<kaava_ipc::ServerMsg> {
        use kaava_ipc::{ResumeMode, ServerMsg};
        if mode == ResumeMode::Choose {
            bail!("resume_in resumes a conversation: Choose is Claude's own picker");
        }
        // Session 0 is no tab: the checks' refusals name it. Its adapter is the one named (Codex's
        // conversation by Codex), else Claude's.
        let agent = match agent {
            Some(id) => crate::agents::adapter(id).filter(|a| a.caps().resume).ok_or_else(|| anyhow!("no agent named {id:?} resumes a conversation"))?,
            None => self.resumer(0),
        };
        let chosen = self.choose_profile(None, Some(&cwd))?;
        let _one = self.resuming.turn((mode == ResumeMode::Resume).then_some(conv.as_str()));
        let folder = match self.checked_as(agent, 0, mode, Some(&conv), None, Some(&cwd), chosen.as_ref()) {
            Ok(f) => f,
            Err(refused) => return Ok(*refused),
        };
        let args = agent.resume_args(resume_mode(mode), &conv).ok_or_else(|| anyhow!("{} resumes no conversation", agent.label()))?;
        let found = crate::binders::worktrees::marker(std::path::Path::new(&folder));
        // Its own program, as a tab's Resume starts it (Codex's CLI in a shell, not Claude Code).
        let (spec, keys) = match agent.program() {
            Program::Claude => crate::programs::resume_spec_profiled(folder.clone(), cols, rows, args, chosen.as_ref(), &self.secrets()),
            _ => crate::programs::agent_resume_spec_profiled(agent, folder.clone(), cols, rows, args, chosen.as_ref(), &self.secrets()),
        }
        .map_err(|e| anyhow!(e))?;
        let known = (mode == ResumeMode::Resume).then(|| (conv.clone(), Some(folder)));
        let session = self.spawn_linked_as(Some(agent), agent.program(), spec, known, None, found, crate::profiles::Launch::new(chosen.as_ref(), keys))?;
        Ok(ServerMsg::Spawned { session })
    }

    /// The adapter that resumes session `id`'s conversation: its own, if it resumes; else (a tab
    /// with no agent of its own: a shell's Choose conversation…) the first that does, Claude, as
    /// before the seam (the adapters plan, Task A4).
    fn resumer(&self, id: SessionId) -> &'static dyn crate::agents::Adapter {
        let own = self.sessions.lock().unwrap().get(&id).and_then(|s| crate::agents::for_session(&s.info));
        let resumes = |a: &&'static dyn crate::agents::Adapter| a.caps().resume;
        own.filter(resumes).or_else(|| crate::agents::ADAPTERS.iter().copied().find(resumes)).expect("an adapter that resumes")
    }

    /// The live tab linked to conversation `conv` (a writer: the tab itself, if live), and its agent's
    /// process, if known: a shell's Codex, typed there, has none (found 2026-12-29: so it held nothing).
    fn held_by(&self, conv: &str) -> Option<(SessionId, Option<u32>)> {
        let live: Vec<(SessionId, Option<u32>)> = self.sessions.lock().unwrap().iter().filter(|(_, s)| s.info.alive).map(|(sid, s)| (*sid, s.child_pid)).collect();
        live.into_iter().find(|(sid, _)| self.link_of(*sid).is_some_and(|l| l.conversation_id.as_deref() == Some(conv)))
    }

    /// Session `id`'s conversation, the folder its link last named, and its start folder.
    fn resume_facts(&self, id: SessionId) -> (Option<String>, Option<String>, Option<String>) {
        let link = self.link_of(id);
        let start = self.sessions.lock().unwrap().get(&id).and_then(|s| s.info.cwd.clone());
        (link.as_ref().and_then(|l| l.conversation_id.clone()), link.and_then(|l| l.cwd), start)
    }

    /// The checks for `mode` (Fork's are Resume's without the live check: another writer is why it
    /// forks; Choose needs only its start folder). The folder, or the refusal to send.
    fn checked(&self, id: SessionId, mode: kaava_ipc::ResumeMode, conv: Option<&str>, link_cwd: Option<&str>, start: Option<&str>, profile: Option<&kaava_ipc::Profile>) -> std::result::Result<String, Box<kaava_ipc::ServerMsg>> {
        self.checked_as(self.resumer(id), id, mode, conv, link_cwd, start, profile)
    }

    /// [`Self::checked`], by adapter `agent`'s rules, in the folder it uses with `profile`.
    #[allow(clippy::too_many_arguments)]
    fn checked_as(&self, agent: &'static dyn crate::agents::Adapter, id: SessionId, mode: kaava_ipc::ResumeMode, conv: Option<&str>, link_cwd: Option<&str>, start: Option<&str>, profile: Option<&kaava_ipc::Profile>) -> std::result::Result<String, Box<kaava_ipc::ServerMsg>> {
        use kaava_ipc::{ResumeMode, ResumeRefusal, ServerMsg};
        let refuse = |reason, live_session, folder| Box::new(ServerMsg::ResumeRefused { session_id: id, reason, live_session, folder });
        if mode == ResumeMode::Choose {
            return start.filter(|f| std::path::Path::new(f).is_dir()).map(str::to_owned).ok_or_else(|| refuse(ResumeRefusal::FolderMissing, None, start.map(str::to_owned)));
        }
        let Some(home) = home_with(agent, profile) else { return Err(refuse(ResumeRefusal::NoTranscript, None, None)) };
        let nobody = |_: u32, _: u64| false;
        let alive: &dyn Fn(u32, u64) -> bool = if mode == ResumeMode::Fork { &nobody } else { &claude_agent::resume::alive };
        use crate::agents::{ResumeCtx, ResumeRefused as Refused};
        // A tab here that holds it: named whatever process it is, and even before its agent has said so itself.
        let holder = conv.filter(|_| mode == ResumeMode::Resume).and_then(|c| self.held_by(c));
        let held = |_: &str| holder.map(|(_, pid)| pid.unwrap_or(0));
        let checked = agent.resume_check(&home, conv, &ResumeCtx { link_cwd, start_cwd: start, alive, held: &held });
        if let (Ok(_), Some((sid, _))) = (&checked, holder) {
            return Err(refuse(ResumeRefusal::LiveHere, Some(sid), None));
        }
        checked.map(|k| k.folder).map_err(|r| match r {
            Refused::NotLinked => refuse(ResumeRefusal::NotLinked, None, None),
            Refused::NoTranscript => refuse(ResumeRefusal::NoTranscript, None, None),
            Refused::FolderMissing { folder } => refuse(ResumeRefusal::FolderMissing, None, Some(folder)),
            Refused::Live { pid } => {
                let here = holder.map(|(sid, _)| sid).or_else(|| self.sessions.lock().unwrap().iter().find(|(_, s)| s.info.alive && s.child_pid == Some(pid)).map(|(sid, _)| *sid));
                match here {
                    Some(sid) => refuse(ResumeRefusal::LiveHere, Some(sid), None),
                    None => refuse(ResumeRefusal::LiveElsewhere, None, None),
                }
            }
        })
    }

    /// Follows Claude tab `id`'s pid file (Task 10): its process's id and creation time recorded,
    /// in memory and in its row, and its link `Pending` (or, for a Resume, `known` from the start:
    /// L7). Nothing if Claude's folder is not one to read (a test's real one).
    fn follow_link(&self, agent: &'static dyn crate::agents::Adapter, id: SessionId, spec: &SpawnSpec, known: Option<(String, Option<String>)>) {
        let Some(dir) = agent.home(spec.env.as_ref()) else { return };
        let child = {
            let mut map = self.sessions.lock().unwrap();
            let Some(s) = map.get_mut(&id) else { return };
            let Pty::Running(h) = &s.pty else { return };
            let Some(child) = h.child() else { return };
            s.links = Some(Arc::clone(&self.links));
            s.child_pid = Some(child.0);
            (child, s.info.key.clone(), s.info.worktree.is_some(), own_worktree(&s.info))
        };
        let ((pid, proc_start), key, isolated, own) = child;
        if let (Some(store), Some(key)) = (&self.store, key) {
            // A Resume is linked from the start: its link row too, so its conversation and folder
            // (its worktree) are recorded for its own next Resume (E2E run 3: a resumed lead had no
            // row, and after a clean `/exit` its Resume went to where Claude relocated it).
            let row = known.clone();
            store.submit(move |db| {
                log_failure("a Claude tab's process", records::session_child(db, &key, pid, proc_start));
                if let Some((conv, cwd)) = row.filter(|(c, _)| !c.is_empty()) {
                    log_failure("a resumed Claude tab's link", records::link_seen(db, &key, &conv, cwd.as_deref(), true));
                }
            });
        }
        self.links.follow_process(agent, id, &dir, (pid, proc_start), (isolated, own), known, Some(spec.cwd.to_string_lossy().into_owned()));
    }

    /// A plain shell tab `id` (no agent): Claude Code started in it is looked for from now on
    /// (`shell_claude`), in the Claude folder its environment names.
    fn watch_shell(&self, id: SessionId, spec: &SpawnSpec) {
        // Another agent typed at its prompt reports itself, or is seen by its title (no watch needed).
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
            s.shell_hub = Some(Arc::downgrade(&self.links));
            s.typed_homes = crate::agents::ADAPTERS.iter().filter(|a| a.program() == Program::Shell).filter_map(|a| Some((*a, a.home(spec.env.as_ref())?))).collect();
            if let Pty::Running(h) = &s.pty {
                s.shell_process = h.child();
            }
        }
        let Some(home) = crate::agents::adapter("claude").and_then(|a| a.home(spec.env.as_ref())) else { return };
        let child = {
            let mut map = self.sessions.lock().unwrap();
            let Some(s) = map.get_mut(&id) else { return };
            let Pty::Running(h) = &s.pty else { return };
            let Some(child) = h.child() else { return };
            s.shells = Some(Arc::clone(&self.links.shells));
            child
        };
        // Outside `sessions`: it may start a watch.
        self.links.shells.shell_started(id, &home, child.0, child.1);
        // It may have ended meanwhile, its exit told before it was started: told again (it is
        // idempotent), so no watch is left for a tab gone.
        let gone = !self.sessions.lock().unwrap().get(&id).is_some_and(|s| s.info.alive && s.shells.is_some());
        if gone {
            self.links.shells.shell_ended(id);
        }
    }

    /// Every change of a Claude tab's link goes to `backlog` from now on ([`ServerMsg::Link`]),
    /// after every link known now (restored tabs' included).
    pub fn watch_links(&self, backlog: &Arc<Backlog>) {
        self.links.listen(backlog);
    }

    // ---- The hook feed (M8, `crate::hook_hub`) ----

    /// The hook feed: its setting, its states, its answers.
    pub fn hooks(&self) -> &Arc<crate::hook_hub::HookHub> {
        &self.links.hooks
    }

    /// Session `id`'s link, if it is a Claude tab with one.
    pub fn link_of(&self, id: SessionId) -> Option<AgentLink> {
        self.links.links.lock().unwrap().get(&id).cloned()
    }

    // ---- The review (the review cards plan, Tasks 3 and 5) ----

    /// What the review knows of session `id` from memory: its key, program, state, link and
    /// folders. No file is read.
    pub fn review_facts(&self, id: SessionId) -> Option<crate::review::Facts> {
        let (conv, link_cwd, start) = self.resume_facts(id);
        let sessions = self.sessions.lock().unwrap();
        let info = &sessions.get(&id)?.info;
        Some(crate::review::Facts { key: info.key.clone(), program: Some(info.program), alive: info.alive, conversation_id: conv, link_cwd, start_cwd: start, isolated: info.worktree.as_ref().map(|w| w.branch.clone()), own_worktree: own_worktree(info) })
    }

    /// The agent (Claude) sessions, live and ended, in id order.
    pub fn agent_sessions(&self) -> Vec<SessionId> {
        let mut ids: Vec<SessionId> = self.sessions.lock().unwrap().iter().filter(|(_, s)| s.info.program == Program::Claude).map(|(id, _)| *id).collect();
        ids.sort_unstable();
        ids
    }

    /// From now on, `hook` is told each linked tab whose Spy state changed (the review marks).
    pub fn spy_on_change(&self, hook: claude_agent::spy_watch::ChangeHook) {
        self.links.spy.on_change(hook);
    }

    /// From now on, `hook` is told each Claude tab whose link changed (where it works is known
    /// then): the Chief of Staff's watch re-reads where its lead writes (E2E run 3).
    pub fn on_link(&self, hook: LinkHook) {
        *self.links.on_link.lock().unwrap() = Some(hook);
    }

    /// The linkers made so far: one per adapter whose tab has run, none before (the adapters plan,
    /// Task A3; tests).
    pub fn linkers(&self) -> usize {
        self.links.linkers.lock().unwrap().len()
    }

    /// Pid files read so far (tests).
    pub fn pid_file_reads(&self) -> u64 {
        self.links.linkers_now().iter().map(|l| l.reads()).sum()
    }

    // ---- The Spy (the Spy plan, Task 4) ----

    /// `watch_cards`: every finished agent's card, then each one made; those that ended before anyone
    /// watched are read now.
    pub fn watch_cards(&self, backlog: &Arc<Backlog>) {
        self.links.cards.watch(backlog);
        for (id, state) in self.links.spy.states() {
            self.links.cards.spy(id, &state);
        }
        // The tabs at their prompt now: what their own agent did last.
        let idle: Vec<SessionId> = self.sessions.lock().unwrap().iter().filter(|(_, s)| s.info.alive && s.turn_phase == Some(timeline::capture::Phase::Idle)).map(|(id, _)| *id).collect();
        for id in idle {
            if self.link_of(id).is_some_and(|l| l.state == LinkState::Linked) {
                self.links.cards.idle(id);
            }
        }
    }

    /// Every linked tab's Spy state goes to `backlog` from now on ([`kaava_ipc::ServerMsg::Spy`]),
    /// after every one known now; `batched`: the states of one pass in one
    /// [`kaava_ipc::ServerMsg::Spies`].
    pub fn watch_spy(&self, backlog: &Arc<Backlog>, batched: bool) {
        self.links.spy.listen_as(backlog, batched);
    }

    /// From now on, `hook` is told each file a linked tab's edit calls name (the server wires the
    /// repo watcher's `touched` here: repo safety §7, step 4).
    pub fn spy_on_edit(&self, hook: claude_agent::spy_watch::EditHook) {
        self.links.spy.on_edit(hook);
    }

    /// The answer to `spy_detail`: child `child`'s last tool calls in tab `id`'s conversation.
    pub fn spy_detail(&self, id: SessionId, child: &str) -> kaava_ipc::ServerMsg {
        self.links.spy.detail(id, child)
    }

    /// A new session id from the tabs' own counter: an ACP session's (the ACP plan, §4), so no ACP
    /// session and no tab have the same id.
    pub fn next_session_id(&self) -> SessionId {
        self.next_id.fetch_add(1, Ordering::SeqCst)
    }

    /// The collision radar (its plan): the touch index, fed by the Spy and the repo watcher.
    pub fn radar(&self) -> &Arc<crate::radar::Radar> {
        &self.links.radar
    }

    /// The build and test runs the Spy saw (its plan, Task 11), per worktree: the status bar's and
    /// the review's checks.
    pub fn checks(&self) -> &Arc<crate::checks::book::Book> {
        &self.links.checks
    }

    // ---- The quota forecaster (its plan, Task 5; usage/service.rs) ----

    /// Starts the usage service with `cfg` (once; a later call does nothing): the Spy's tail hands
    /// it linked tabs' usage, and every link and end tells it whose usage is whose.
    pub fn start_usage(&self, cfg: crate::usage::service::Config) {
        if self.links.usage.get().is_some() {
            return;
        }
        let hub = crate::usage::service::UsageHub::start(cfg);
        let weak = Arc::downgrade(&hub);
        let hooks = Arc::downgrade(&self.links.hooks);
        self.links.spy.on_usage(Arc::new(move |batches| {
            if let Some(h) = hooks.upgrade() {
                h.usage(&batches);
            }
            if let Some(h) = weak.upgrade() {
                h.spy(batches);
            }
        }));
        // The tabs linked already (none, when it starts with the supervisor).
        for (id, link) in self.links.links.lock().unwrap().iter() {
            if let (LinkState::Linked, Some(conv)) = (link.state, link.conversation_id.as_deref()) {
                hub.linked(*id, conv);
            }
        }
        let _ = self.links.usage.set(hub);
    }

    /// The usage service, once started.
    pub fn usage(&self) -> Option<&Arc<crate::usage::service::UsageHub>> {
        self.links.usage.get()
    }

    /// The composer's receipts from the transcript (the controller plan, M1.2).
    pub fn receipts(&self) -> &Arc<claude_agent::receipts::Receipts> {
        &self.links.receipts
    }

    /// Transcript and meta files the Spy has opened so far (tests: gate A2).
    pub fn spy_reads(&self) -> u64 {
        self.links.spy.reads()
    }

    /// Tab `id`'s last Spy messages, each with how long it waited in the supervisor (tests: A3,
    /// see `SpyWatch::waits`).
    pub fn spy_waits(&self, id: SessionId) -> Vec<(Duration, kaava_ipc::SpyState)> {
        self.links.spy.waits(id)
    }

    /// The Spy's change notifications armed now (tests: none once every Claude tab has ended).
    pub fn spy_watches(&self) -> usize {
        self.links.spy.watches()
    }

    /// Starts session `id`'s process (registered already, `Pty::Starting`) and stores its handles.
    /// If it cannot start, the session is removed, and its row too (`forget_row`) or left as it was
    /// (a restored shell that could not continue keeps its saved state).
    fn start_process(&self, id: SessionId, info: SessionInfo, spec: &SpawnSpec, forget_row: bool) -> Result<SessionInfo> {
        let on_output = {
            let (sessions, timers) = (Arc::clone(&self.sessions), Arc::clone(&self.timers));
            move |bytes: &[u8]| record_output(&sessions, &timers, id, bytes)
        };
        let on_exit = {
            let sessions = Arc::clone(&self.sessions);
            move |code: Option<u32>| record_exit(&sessions, id, code)
        };

        // M8: with the hook feed on, the tab's environment names it and the intake (D3).
        self.links.hooks.folder(id, Some(spec.cwd.to_string_lossy().into_owned()));
        let hooked = self.links.hook_env(id).map(|vars| {
            let mut env = spec.env.clone().unwrap_or_else(|| std::env::vars_os().collect());
            env.retain(|(k, _)| !vars.iter().any(|(n, _)| n.eq_ignore_ascii_case(k)));
            env.extend(vars);
            SpawnSpec { program: spec.program.clone(), args: spec.args.clone(), cwd: spec.cwd.clone(), cols: spec.cols, rows: spec.rows, env: Some(env), restored: spec.restored }
        });
        let spec = hooked.as_ref().unwrap_or(spec);
        match pty::spawn(spec, on_output, on_exit) {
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
                self.binders_changed();
                Ok(info)
            }
            Err(e) => {
                let gone = self.sessions.lock().unwrap().remove(&id);
                // It never ran: its keys leave the redactor now.
                if let Some(token) = gone.as_ref().and_then(|s| s.redact) {
                    crate::state::redact::global().release(token);
                }
                drop(gone);
                self.started.notify_all();
                if let Some(saver) = &self.saver {
                    saver.removed(id);
                }
                if let (Some(store), Some(key), true) = (&self.store, info.key, forget_row) {
                    store.submit(move |db| log_failure("a session that did not start", records::session_removed(db, &key)));
                }
                self.binders_changed();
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
        self.prepare_restored(id);
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        let lane = s.open_lane(backlog, None);
        Self::subscribe(s, backlog, &lane);
        Ok(lane)
    }

    /// Subscribes `lane` to `s`'s live output, if `s` is alive (an ended session sends nothing more).
    fn subscribe(s: &mut Session, backlog: &Arc<Backlog>, lane: &Arc<Lane>) {
        if s.info.alive {
            s.subscribers.insert(lane.id(), Subscriber::Backlog(Arc::clone(backlog), Arc::clone(lane)));
        }
    }

    /// A client no longer shows session `id` (a hidden tab): its attachment becomes a hidden one
    /// ([`Hidden`]), which streams on in its `live` lane while the session's output is light, and
    /// is held while it is heavy (see the module docs): at once if it is heavy now, all under one
    /// lock, so every byte of output goes either to the lane or after the hold. A held attachment
    /// gets `Activity` once (at the first output after the pause; a streaming one too) and
    /// `Exited`, at once for a session that has already ended and is not attached here (`live`
    /// is `None`). Queries in output it is held for, and in what the lane held unwritten, are
    /// answered by the supervisor (unless another client streams the session).
    ///
    /// `Ok(None)`: the session has ended and `live` delivers the rest and its exit; it stays as it is.
    pub fn pause(&self, id: SessionId, backlog: &Arc<Backlog>, live: Option<&Arc<Lane>>) -> Result<Option<Arc<Hidden>>> {
        self.pause_at(id, backlog, live, Instant::now())
    }

    fn pause_at(&self, id: SessionId, backlog: &Arc<Backlog>, live: Option<&Arc<Lane>>, now: Instant) -> Result<Option<Arc<Hidden>>> {
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        if !s.info.alive {
            if live.is_some() {
                return Ok(None);
            }
            backlog.send(kaava_ipc::ServerMsg::Exited { session_id: id, exit_code: s.info.exit_code, killed: s.killed });
            return Ok(Some(Hidden::new(id, backlog, None)));
        }
        let lane = live.map(|lane| {
            s.subscribers.remove(&lane.id());
            lane.set_lingers(true);
            Arc::clone(lane)
        });
        let hidden = Hidden::new(id, backlog, lane);
        {
            let mut st = hidden.state.lock().unwrap();
            if st.lane.as_ref().is_some_and(|lane| lane.is_stale()) || s.heavy(now) {
                let owed = st.hold(backlog);
                s.answer(&owed);
            }
        }
        s.subscribers.insert(hidden.key, Subscriber::Hidden(Arc::clone(&hidden)));
        Ok(Some(hidden))
    }

    /// The client shows session `id` again: its hidden attachment (from [`Self::pause`]) becomes a
    /// lane of `backlog` that streams as any does, atomically as an attach. Every resume is
    /// answered by `Attached` and a frame. One that streamed while hidden goes on in its lane,
    /// after what is queued there: `Attached` (`catch_up`) and an empty frame. A held one gets a
    /// new lane: if the client's terminal is at a known stream offset, the session is alive and
    /// the scrollback still holds everything since and it is at most [`CATCH_UP_MAX`], `Attached`
    /// (`catch_up`) and only that output; otherwise `Attached` and a snapshot. Then live output.
    pub fn resume(&self, id: SessionId, backlog: &Arc<Backlog>, hidden: &Hidden) -> Result<Arc<Lane>> {
        self.prepare_restored(id);
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        s.subscribers.remove(&hidden.key);
        let mut st = hidden.state.lock().unwrap();
        let lane = match st.lane.take() {
            Some(lane) if backlog.caught_up(&lane, s.info.clone(), s.flags, s.delivered) => {
                lane.set_lingers(false);
                lane
            }
            streaming => {
                st.lane = streaming;
                let owed = st.hold(backlog);
                s.answer(&owed);
                s.open_lane(backlog, st.position)
            }
        };
        Self::subscribe(s, backlog, &lane);
        Ok(lane)
    }

    /// Ends a hidden attachment (from [`Self::pause`]); what its lane held unwritten is answered for.
    pub fn detach_hidden(&self, id: SessionId, hidden: &Hidden) {
        let mut map = self.sessions.lock().unwrap();
        let owed = hidden.state.lock().unwrap().hold(&hidden.backlog);
        if let Some(s) = map.get_mut(&id) {
            s.subscribers.remove(&hidden.key);
            s.answer(&owed);
        }
    }

    /// The backlog overran `lane` (or let go of it): whatever attachment it belongs to here stops
    /// using it (a hidden one is held), and the queries in what it dropped unwritten are answered.
    pub fn lane_dropped(&self, id: SessionId, lane: &Arc<Lane>) {
        let mut map = self.sessions.lock().unwrap();
        let Some(s) = map.get_mut(&id) else { return };
        let mut owed = Vec::new();
        s.subscribers.retain(|_, sub| match sub {
            Subscriber::Backlog(_, l) => !Arc::ptr_eq(l, lane),
            Subscriber::Hidden(h) => {
                let mut st = h.state.lock().unwrap();
                if st.lane.as_ref().is_some_and(|l| Arc::ptr_eq(l, lane)) {
                    owed.extend(st.hold(&h.backlog));
                }
                true
            }
            Subscriber::Channel(_) => true,
        });
        owed.extend(lane.take_unanswered());
        s.answer(&owed);
    }

    fn attach_with(&self, id: SessionId) -> Result<Attachment> {
        let mut map = self.sessions.lock().unwrap();
        let s = Self::attachable(&mut map, id)?;
        let (tx, rx) = unbounded_channel();
        let subscriber = next_key();
        let replay_frame = s.replay_frame();
        let screen = s.screen_frame().map(|(mut frame, cols, rows)| {
            frame.drain(..FRAME_HEADER);
            Screen { bytes: frame, cols, rows }
        });
        // An exited session sends nothing more, so its subscriber's channel ends straight away.
        if s.info.alive {
            s.subscribers.insert(subscriber, Subscriber::Channel(tx));
        }
        Ok(Attachment { info: s.info.clone(), kitty_flags: s.flags, replay_frame, screen, events: rx, subscriber })
    }

    fn attachable(map: &mut HashMap<SessionId, Session>, id: SessionId) -> Result<&mut Session> {
        let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        if s.is_starting() {
            bail!("session {id} is still starting");
        }
        Ok(s)
    }


    /// Ends an attachment (a lane, or a channel). What a lane still held unwritten is answered
    /// for (see [`Lane`]).
    pub fn detach(&self, id: SessionId, subscriber: u64) {
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
            s.unsubscribe(subscriber);
        }
    }

    /// The kitty keyboard flags of session `id` as of its delivered output (`None`: no such session).
    pub fn kitty_flags(&self, id: SessionId) -> Option<u8> {
        self.sessions.lock().unwrap().get(&id).map(|s| s.flags)
    }

    /// A copy of session `id`'s raw scrollback (`None`: no such session), read without
    /// subscribing. For tests and diagnostics that watch a session's output while who answers its
    /// queries matters: an attachment, even one held for a moment, is a live client, and the
    /// supervisor leaves the queries in output it receives to it.
    pub fn raw_scrollback(&self, id: SessionId) -> Option<Vec<u8>> {
        self.sessions.lock().unwrap().get(&id).map(|s| {
            let mut out = Vec::with_capacity(s.scrollback.len());
            s.scrollback.append_to(&mut out);
            out
        })
    }

    /// Every reply byte the supervisor has answered session `id`'s queries with (`None`: no such
    /// session). For tests and diagnostics: who answered what.
    pub fn answered_bytes(&self, id: SessionId) -> Option<u64> {
        self.sessions.lock().unwrap().get(&id).map(|s| s.answered)
    }

    /// The replies the supervisor has sent session `id`'s program as their output was delivered
    /// (no client streamed it), and the longest any of them waited in the supervisor: from the
    /// reader handing over the first byte not yet delivered to the reply's leaving for the
    /// program's input (`None`: no such session). For tests and diagnostics: how long the
    /// supervisor itself took to answer, apart from ConPTY's transit and the program's own wait.
    pub fn reply_waits(&self, id: SessionId) -> Option<(u64, Duration)> {
        self.sessions.lock().unwrap().get(&id).map(|s| s.reply_waits)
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
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        // What the user types is their draft (compose.rs); Kaava's own writes never come here.
        s.draft.input(&data, Instant::now());
        match (&s.pty, &s.input) {
            (Pty::Running(_), Some(input)) => {
                if let Some(saver) = &s.saver {
                    saver.input(id, &data, Instant::now());
                }
                input.send(data).map_err(|_| anyhow!("session {id} is not accepting input"))
            }
            (Pty::Running(_), None) => Err(anyhow!("session {id} is not accepting input")),
            (Pty::Starting { .. }, _) => Err(anyhow!("session {id} is still starting")),
            (Pty::Released, _) => Err(anyhow!("session {id} has exited")),
        }
    }

    // ---- Kaava Remote (docs/design/phone-remote; crate::remote) ----

    /// An agent tab's conversation, from its own transcript, secrets masked (blocking): what came after
    /// byte `from` if `conv` is still its conversation, else its last `most` items.
    pub fn talk(&self, id: SessionId, conv: Option<&str>, from: Option<u64>, most: u32) -> Option<kaava_ipc::RemoteTalk> {
        use crate::agents::talk;
        let (now, path, kind) = self.talk_file(id)?;
        let from = from.filter(|_| conv == Some(now.as_str()));
        let r = talk::read(&path, kind, &now, from, (most as usize).clamp(1, kaava_ipc::MAX_TALK)).ok()?;
        let items = if r.items.is_empty() { r.items } else { self.masked(id, r.items)? };
        Some(kaava_ipc::RemoteTalk { conv: now, from: r.from, to: r.to, items, more: r.more })
    }

    /// What tool call `step` of `conv` printed and changed, secrets masked (blocking). Masked before it
    /// is cut to size, so no secret is cut in two and missed.
    pub fn talk_step(&self, id: SessionId, conv: &str, step: &str) -> Option<kaava_ipc::RemoteStep> {
        use crate::agents::step;
        let (now, path, kind) = self.talk_file(id)?;
        if now != conv {
            return None;
        }
        let found = step::find(&path, kind, &now, step).ok()??;
        let masked = self.masked(id, found.step)?;
        Some(step::sized(masked, found.keep_end))
    }

    /// What run `run`, sent out by tab `id`'s Claude, did, secrets masked (blocking).
    pub fn sent_talk(&self, id: SessionId, run: &str, from: Option<u64>) -> Option<kaava_ipc::RemoteTalk> {
        self.masked(id, self.links.sent.talk(id, run, from)?)
    }

    /// The folder session `id`'s agent works in.
    pub(crate) fn work_folder(&self, id: SessionId) -> Option<std::path::PathBuf> {
        let (_, link_cwd, start) = self.resume_facts(id);
        link_cwd.or(start).map(std::path::PathBuf::from).filter(|p| p.is_dir())
    }

    /// The last test run tab `id`'s conversation shows, and whether files were edited after it (blocking).
    pub(crate) fn last_tests(&self, id: SessionId) -> Option<kaava_ipc::Check> {
        use crate::agents::{step, talk};
        let (now, path, kind) = self.talk_file(id)?;
        let items = talk::read(&path, kind, &now, None, kaava_ipc::MAX_TALK).ok()?.items;
        let check = crate::checks::last_tests(&items, id, |call| step::find(&path, kind, &now, call).ok().flatten().map(|f| f.step.output))?;
        self.masked(id, check)
    }

    /// Shell `id`'s commands that changed after `after`, of the run `run`; another run's, or none:
    /// its last `most` (blocking: they are drawn here, off the lock). `None`: its prompt has no hook.
    pub fn shell_commands(&self, id: SessionId, run: Option<&str>, after: u64, most: u32) -> Option<kaava_ipc::RemoteShell> {
        let (shell, commands) = {
            let map = self.sessions.lock().unwrap();
            let s = map.get(&id).filter(|s| s.commands.hooked())?;
            let now = s.info.key.clone().unwrap_or_else(|| id.to_string());
            let after = if run == Some(now.as_str()) { after } else { 0 };
            let l = s.commands.since(after, (most as usize).clamp(1, crate::shell_cmds::MOST));
            (kaava_ipc::RemoteShell { run: now, rev: s.commands.rev(), first: s.commands.first(), commands: Vec::new() }, l)
        };
        let commands = commands.into_iter().map(crate::shell_cmds::draw).collect();
        self.masked(id, kaava_ipc::RemoteShell { commands, ..shell })
    }

    /// Tab `id`'s conversation, its transcript, and whose it is.
    fn talk_file(&self, id: SessionId) -> Option<(String, std::path::PathBuf, crate::agents::talk::Kind)> {
        self.links.talk_file(id)
    }

    /// An agent tab's last finished answer, from its own transcript, secrets masked as a brief's are
    /// (blocking). `None`: a shell, a tab not linked yet, or nothing answered.
    pub fn last_answer(&self, id: SessionId) -> Option<kaava_ipc::RemoteAnswer> {
        use crate::agents::{claude::brief, talk};
        let (conv, path, kind) = self.talk_file(id)?;
        let (text, prompt, at) = talk::last_answer(&path, kind, &conv).ok()??;
        let b = self.masked_brief(id, kaava_ipc::Brief { last_prompt: prompt.map(|p| brief::cap(&p, brief::TEXT_CAP)), last_reply: Some(text), ..Default::default() });
        let mut text = b.last_reply?;
        let cut = text.len() > kaava_ipc::MAX_ANSWER;
        text.truncate(text.floor_char_boundary(kaava_ipc::MAX_ANSWER));
        Some(kaava_ipc::RemoteAnswer { text, prompt: b.last_prompt, at: at.and_then(|t| crate::agents::clock::parse(&t)), cut })
    }

    /// What each tab is doing, for phones.
    pub fn tab_states(&self) -> &crate::desk::TabStates {
        &self.links.tabs
    }

    /// Ends session `id` and removes it, waiting up to `wait` for its end (blocking).
    pub fn close(&self, id: SessionId, wait: Duration) {
        let until = Instant::now() + wait;
        let _ = self.kill(id);
        while self.sessions.lock().unwrap().get(&id).is_some_and(|s| s.info.alive) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        if self.sessions.lock().unwrap().contains_key(&id) {
            let _ = self.kill(id);
        }
    }

    /// The user's switch: off, the server refuses every one of its messages, and every view ends.
    pub fn set_phone_remote(&self, on: bool) {
        self.phone_remote.store(on, Ordering::SeqCst);
        // Someone away is told of a question sooner.
        self.links.triggers.set_idle(on.then_some(crate::remote::pc_idle as fn() -> Duration));
        if !on {
            let held: Vec<SessionId> = {
                let mut map = self.sessions.lock().unwrap();
                for id in self.views.state.lock().unwrap().book.close_all() {
                    if let Some(s) = map.get_mut(&id) {
                        s.view = None;
                    }
                }
                map.iter().filter(|(_, s)| s.hold.is_some()).map(|(id, _)| *id).collect()
            };
            for id in held {
                self.views.give_back(&self.sessions, id);
            }
        }
    }

    /// `size_take`: connection `conn`'s phone fits session `id` to `cols` x `rows`. Not while it is
    /// asking (a question is never redrawn under the user's finger).
    pub fn size_take(&self, conn: usize, id: SessionId, cols: u16, rows: u16) -> Result<(u16, u16), kaava_ipc::RemoteRefusal> {
        use kaava_ipc::RemoteRefusal as No;
        let (least_cols, least_rows) = kaava_ipc::MIN_PHONE_SIZE;
        let (cols, rows) = session_size(cols, rows).map_err(|_| No::Bad)?;
        let size = (cols.max(least_cols), rows.max(least_rows));
        let _one = self.views.sizing.lock().unwrap();
        let pc = {
            let map = self.sessions.lock().unwrap();
            let s = map.get(&id).ok_or(No::NoSession)?;
            if !matches!(s.pty, Pty::Running(_)) {
                return Err(No::Ended);
            }
            if s.asking() {
                return Err(No::Asking);
            }
            s.hold.as_ref().map_or(s.size, |h| h.pc)
        };
        self.views.state.lock().unwrap().restore.remove(&id);
        self.views.apply(&self.sessions, id, size, Some(Hold { conn, pc }));
        Ok(size)
    }

    /// `size_release`: session `id`'s size is the PC's again.
    pub fn size_release(&self, id: SessionId) {
        self.views.give_back(&self.sessions, id);
    }

    /// Connection `conn`'s phone has left session `id` (`map` locked): the PC gets its size back
    /// after the grace, unless the phone is there again.
    fn phone_left(&self, map: &HashMap<SessionId, Session>, conn: usize, id: SessionId) {
        if map.get(&id).and_then(|s| s.hold.as_ref()).is_some_and(|h| h.conn == conn) {
            self.views.with_state(|st| {
                st.restore.insert(id, Instant::now() + st.grace.unwrap_or(kaava_ipc::SIZE_GRACE));
                true
            });
        }
    }

    /// Tests: a shorter [`kaava_ipc::SIZE_GRACE`].
    #[doc(hidden)]
    pub fn set_size_grace(&self, grace: Duration) {
        self.views.state.lock().unwrap().grace = Some(grace);
    }

    /// `view_open`: `sink`'s view of session `id`, in place of its last.
    pub fn view_open(&self, sink: peek::Sink, id: SessionId, lines: u16) -> Result<(), kaava_ipc::RemoteRefusal> {
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id).ok_or(kaava_ipc::RemoteRefusal::NoSession)?;
        if s.engine.is_none() {
            return Err(kaava_ipc::RemoteRefusal::Ended);
        }
        s.view = Some(Arc::clone(&self.views));
        // The phone is there (again, on a new connection): the size it holds stays.
        if let Some(h) = &mut s.hold {
            h.conn = sink.conn;
        }
        let conn = sink.conn;
        let left = {
            let mut st = self.views.state.lock().unwrap();
            st.restore.remove(&id);
            st.book.of(conn).filter(|old| *old != id)
        };
        if let Some(old) = left {
            self.phone_left(&map, conn, old);
        }
        let mut free = None;
        self.views.with(|b| {
            free = b.open(sink, id, lines, Instant::now());
            true
        });
        if let Some(s) = free.and_then(|id| map.get_mut(&id)) {
            s.view = None;
        }
        Ok(())
    }

    pub fn view_ack(&self, conn: usize, id: SessionId, seq: u64) {
        self.views.with(|b| b.ack(conn, id, seq, Instant::now()));
    }

    /// The phone scrolls the program in session `id` ([`crate::remote::scroll`]): never one that is
    /// asking, whose arrows would move its choice. It is no typing: no draft, nothing in the log.
    pub fn view_scroll(&self, id: SessionId, lines: i16) {
        let now = Instant::now();
        let mut map = self.sessions.lock().unwrap();
        let Some(s) = map.get_mut(&id).filter(|s| s.info.alive && s.input.is_some() && !s.asking()) else { return };
        let bytes = s.with_engine("scroll", |e| {
            e.settle();
            crate::remote::scroll(lines, e.mode(), e.term().columns() as u16, e.term().screen_lines() as u16)
        });
        if let Some(bytes) = bytes.filter(|b| !b.is_empty()) {
            s.type_now(&bytes, now);
        }
    }

    /// Closes connection `conn`'s view (of `id` only, if given).
    pub fn view_close(&self, conn: usize, id: Option<SessionId>) {
        let mut map = self.sessions.lock().unwrap();
        let (left, free) = {
            let mut st = self.views.state.lock().unwrap();
            (st.book.of(conn).filter(|of| id.is_none_or(|id| id == *of)), st.book.close(conn, id))
        };
        if let Some(left) = left {
            self.phone_left(&map, conn, left);
        }
        if let Some(s) = free.and_then(|id| map.get_mut(&id)) {
            s.view = None;
        }
    }

    pub fn phone_remote(&self) -> bool {
        self.phone_remote.load(Ordering::SeqCst)
    }

    /// The phone's typing: its items, all or none, if its guard still holds, the check and the
    /// write in one hold of the `sessions` lock (nothing the program draws can come between). It
    /// is the user's own typing, as [`Self::send_input`]'s is. An id written in the last minute
    /// is not written again.
    pub fn remote_input(&self, r: &kaava_ipc::RemoteInput) -> Result<(), kaava_ipc::RemoteRefusal> {
        use kaava_ipc::RemoteRefusal as No;
        crate::remote::check(r)?;
        let now = Instant::now();
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&r.session_id).ok_or(No::NoSession)?;
        let mut ids = self.remote_ids.lock().unwrap();
        if ids.holds(r.session_id, &r.id, now) {
            return Ok(());
        }
        if !s.info.alive || s.input.is_none() {
            return Err(No::Ended);
        }
        if r.guard.not_asking && s.asking() {
            return Err(No::Asking);
        }
        let screen = s.with_engine("remote", |e| {
            e.settle();
            (e.mode(), (!r.guard.rows.is_empty()).then(|| timeline::frame::Grid::copy(e)))
        });
        let (mode, grid) = screen.map_or((None, None), |(m, g)| (Some(m), g));
        if !r.guard.rows.is_empty() && !grid.is_some_and(|g| crate::remote::shows(&timeline::frame::Frame::build(&g), &r.guard.rows)) {
            return Err(No::Changed);
        }
        let bytes = crate::remote::encode(&r.items, mode)?;
        #[cfg(test)]
        self.between();
        s.draft.input(&bytes, now);
        if !s.type_now(&bytes, now) {
            return Err(No::Ended);
        }
        ids.wrote(r.session_id, &r.id, now);
        self.views.with(|b| b.typed(r.session_id, now));
        Ok(())
    }

    /// The phone's picture `n` for `r`: its file's path in a paste of its own, checked and written in
    /// one hold as [`Self::remote_input`] is. How many pictures the screen showed before it; `None`:
    /// it was written already.
    pub fn remote_photo(&self, r: &kaava_ipc::RemoteInput, n: usize, path: &str) -> Result<Option<usize>, kaava_ipc::RemoteRefusal> {
        use kaava_ipc::RemoteRefusal as No;
        let now = Instant::now();
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&r.session_id).ok_or(No::NoSession)?;
        let mut ids = self.remote_ids.lock().unwrap();
        // No id a phone may send has a `#`.
        let id = format!("{}#{n}", r.id);
        if ids.holds(r.session_id, &r.id, now) || ids.holds(r.session_id, &id, now) {
            return Ok(None);
        }
        if !s.info.alive || s.input.is_none() {
            return Err(No::Ended);
        }
        if r.guard.not_asking && s.asking() {
            return Err(No::Asking);
        }
        let before = s.pictures_shown();
        let mode = s.with_engine("remote", |e| e.mode());
        let paste = kaava_ipc::RemoteItem::Paste { text: path.into(), enter: false, lines: false };
        // A space after it keeps it apart from what follows, attached or not.
        let bytes = crate::remote::encode(&[paste, kaava_ipc::RemoteItem::Text { text: " ".into() }], mode)?;
        s.draft.input(&bytes, now);
        if !s.type_now(&bytes, now) {
            return Err(No::Ended);
        }
        ids.wrote(r.session_id, &id, now);
        self.views.with(|b| b.typed(r.session_id, now));
        Ok(Some(before))
    }

    /// How many attached pictures tab `id`'s screen shows ([`crate::photos::pictures`]).
    pub fn pictures_shown(&self, id: SessionId) -> usize {
        self.sessions.lock().unwrap().get_mut(&id).map_or(0, |s| s.pictures_shown())
    }

    // ---- The send primitive (the controller plan, M1.1; compose.rs) ----

    /// **The send primitive.** Writes `bytes` into session `id`'s terminal if, and only if, `rule`
    /// says [`Verdict::Type`] of it, the check and the write made in one hold of the `sessions`
    /// lock: nothing the session's output says can change between them (C1). Kaava's own write:
    /// never counted as the user's draft. Gives the verdict (an unknown session:
    /// `Skip(NoSession)`; one that takes no input after all: `Skip(Ended)`). The composer's paste is
    /// [`Self::compose`]; another feature that types (the radar's Interrupt, an Esc) brings its
    /// own rule over the same [`Recipient`].
    pub fn type_checked(&self, id: SessionId, bytes: &[u8], rule: impl FnOnce(&Recipient) -> Verdict) -> Verdict {
        let now = Instant::now();
        let mut map = self.sessions.lock().unwrap();
        let Some(s) = map.get_mut(&id) else { return Verdict::Skip(kaava_ipc::ReceiptReason::NoSession) };
        let verdict = rule(&s.recipient(now));
        #[cfg(test)]
        self.between();
        if verdict == Verdict::Type && !s.type_now(bytes, now) {
            return Verdict::Skip(kaava_ipc::ReceiptReason::Ended);
        }
        verdict
    }

    /// The composer's send ([`kaava_ipc::ClientMsg::Compose`]; MC1-MC3): `text` into each session
    /// of `to`, as [`compose::paste`] makes it, each recipient checked by [`compose::check`] and
    /// written in the same lock hold. `wait`: a Working recipient's copy is held (MC3) and typed
    /// at its next settled Idle, after every check again. One receipt per recipient goes to
    /// `sink` now, and more as a held copy moves on. A bad message (see [`compose::message`]) is an
    /// error, and nothing is typed anywhere.
    pub fn compose(&self, id: &str, to: &[SessionId], text: &str, wait: bool, sink: &Arc<Backlog>) -> Result<()> {
        use kaava_ipc::{ReceiptReason, ReceiptState};
        let (to, bytes) = compose::message(id, to, text).map_err(|e| anyhow!(e))?;
        let rule = Rule { many: to.len() > 1, command: compose::is_command(text), wait, held: false };
        let hash = claude_agent::tail::prompt_hash(text);
        for session in to {
            let now = Instant::now();
            let mut map = self.sessions.lock().unwrap();
            let Some(s) = map.get_mut(&session) else {
                receipt(sink, id, session, ReceiptState::Skipped, Some(ReceiptReason::NoSession));
                continue;
            };
            if s.held.is_some() {
                receipt(sink, id, session, ReceiptState::Skipped, Some(ReceiptReason::AlreadyHolding));
                continue;
            }
            let verdict = compose::check(&s.recipient(now), rule);
            #[cfg(test)]
            self.between();
            match verdict {
                Verdict::Type if s.type_now(&bytes, now) => s.sent(id, hash, sink),
                Verdict::Type => receipt(sink, id, session, ReceiptState::Skipped, Some(ReceiptReason::Ended)),
                Verdict::Hold(reason) => {
                    let trust_seen = reason == ReceiptReason::TrustFolder;
                    s.held = Some(Held { id: id.to_owned(), bytes: bytes.clone(), hash, rule: Rule { held: true, ..rule }, sink: Arc::clone(sink), reason, trust_seen });
                    receipt(sink, id, session, ReceiptState::Held, Some(reason));
                    s.arm_held_typing(now);
                }
                Verdict::Skip(reason) => receipt(sink, id, session, ReceiptState::Skipped, Some(reason)),
            }
        }
        Ok(())
    }

    /// Cancels message `id`'s copy held for session `session` ([`kaava_ipc::ClientMsg::CancelHeld`]):
    /// its receipt `cancelled`. Nothing if no such copy is held.
    pub fn cancel_held(&self, id: &str, session: SessionId) {
        let mut map = self.sessions.lock().unwrap();
        if let Some(s) = map.get_mut(&session)
            && s.held.as_ref().is_some_and(|h| h.id == id)
        {
            let h = s.held.take().expect("held");
            receipt(&h.sink, id, session, kaava_ipc::ReceiptState::Cancelled, None);
        }
    }

    /// "Send now" for message `id`'s copy held for session `session`
    /// ([`kaava_ipc::ClientMsg::SendHeld`]): it no longer waits for a turn to end, and is checked
    /// again at once. Nothing if no such copy is held.
    pub fn send_held(&self, id: &str, session: SessionId) {
        let mut map = self.sessions.lock().unwrap();
        if let Some(s) = map.get_mut(&session)
            && let Some(h) = s.held.as_mut().filter(|h| h.id == id)
        {
            h.rule.wait = false;
            s.retry_held(Instant::now());
        }
    }

    // ---- The radar's Interrupt and Hold (docs/plans/2026-11-27-collision-radar.md, Task 6) ----

    /// **Interrupt** ([`kaava_ipc::ClientMsg::Interrupt`]): Esc, exactly one byte, into session
    /// `id` through the send primitive, under [`compose::interrupt`]'s rule (settled Working only),
    /// checked and written in one hold of the lock. The verdict: `Type` (written) or `Skip(why)`.
    /// Never automatic: only a client's message calls it (CR6).
    pub fn interrupt(&self, id: SessionId) -> Verdict {
        self.type_checked(id, compose::ESC, compose::interrupt)
    }

    /// **Hold** ([`kaava_ipc::ClientMsg::SetHold`]): while `on`, no composer message is typed into
    /// session `id` (each that may wait waits, `on_hold`); off, a waiting one is checked again at
    /// once. Kaava-side only: the program's output, its turn and the user's own keys are untouched.
    /// It shows in the session's info (`held`, sent only when true). Memory only.
    pub fn set_hold(&self, id: SessionId, on: bool) -> Result<()> {
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        s.info.held = on.then_some(true);
        // A run's steps for it are held too (MC15: Send off until Release).
        self.links.runs.held(id, on);
        s.retry_held(Instant::now());
        Ok(())
    }

    /// The playbook runner (the controller plan, M2.2).
    pub fn runs(&self) -> &Arc<crate::playbooks::hub::RunHub> {
        &self.links.runs
    }

    /// What the playbook runner reads of every tab: its program, whether its agent takes the
    /// composer's messages, alive, held, the folder it works in (its link's, else its start
    /// folder) and its settled phase.
    pub fn run_tabs(&self) -> Vec<crate::playbooks::ops::TabFact> {
        let mut map = self.sessions.lock().unwrap();
        let mut out: Vec<crate::playbooks::ops::TabFact> = map
            .values_mut()
            .map(|s| {
                let id = s.info.session_id;
                // Lock order: `sessions`, then the hub's `links`.
                let cwd = self.links.links.lock().unwrap().get(&id).and_then(|l| l.cwd.clone());
                let (facts, _) = s.settler.settled();
                crate::playbooks::ops::TabFact {
                    id,
                    key: s.info.key.clone(),
                    program: s.info.program,
                    composer: crate::agents::for_session(&s.info).is_some_and(|a| a.caps().composer),
                    alive: s.info.alive,
                    held: s.info.held == Some(true),
                    folder: cwd.or_else(|| s.info.cwd.clone()),
                    phase: crate::agents::phase_of(&s.info, facts),
                }
            })
            .collect();
        out.sort_by_key(|t| t.id);
        out
    }

    /// Whether Kaava holds session `id`'s messages (the controller's playbook runner reads it, M2).
    pub fn is_held(&self, id: SessionId) -> bool {
        self.sessions.lock().unwrap().get(&id).is_some_and(|s| s.info.held == Some(true))
    }

    // ---- The radar's Isolate (docs/plans/2026-11-27-collision-radar.md, Task 7; radar/isolate.rs) ----

    /// What Isolate's checks read of session `id`, and the folder it works in (its link's, else its
    /// start folder). `None`: no such session.
    fn isolate_facts(&self, id: SessionId) -> Option<(crate::radar::isolate::Facts, Option<String>, (u16, u16))> {
        let link = self.link_of(id);
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id)?;
        let (facts, _) = s.settler.settled();
        let idle = crate::agents::phase_of(&s.info, facts) == Some(timeline::capture::Phase::Idle);
        let size = s.with_engine("isolate", |e| (e.term().columns() as u16, e.term().screen_lines() as u16)).unwrap_or(s.restored_size);
        let folder = link.as_ref().and_then(|l| l.cwd.clone()).or_else(|| s.info.cwd.clone());
        let f = crate::radar::isolate::Facts {
            program: s.info.program,
            alive: s.info.alive,
            link: link.as_ref().map(|l| l.state),
            conversation: link.and_then(|l| l.conversation_id),
            isolated: s.info.worktree.is_some(),
            idle,
        };
        Some((f, folder, size))
    }

    /// **Isolate's preview** ([`kaava_ipc::ClientMsg::IsolateCheck`]): the checks, the rung, the
    /// worktree's name and branch, the uncommitted files, and the prompt (rung 3's, from the brief),
    /// as `isolate_plan`; or `isolate_refused` with why. Starts nothing, types nothing, writes
    /// nothing; reads the transcript (the brief) and runs only git's read-only allow-list.
    pub fn isolate_check(&self, id: SessionId) -> kaava_ipc::ServerMsg {
        use crate::radar::isolate;
        use kaava_ipc::{IsolateRefusal as R, ServerMsg};
        let refuse = |reason, detail: Option<String>| ServerMsg::IsolateRefused { session_id: id, reason, detail };
        let Some((facts, folder, _)) = self.isolate_facts(id) else { return refuse(R::NoSession, None) };
        if let Err(r) = isolate::check(&facts) {
            return refuse(r, None);
        }
        let Some(folder) = folder else { return refuse(R::NotARepo, None) };
        let plan = match claude_agent::worktree::plan(std::path::Path::new(&folder), id, "", None) {
            Ok(p) => p,
            Err(e) => return refuse(isolate::refused(&e), Some(e.to_string())),
        };
        let Some(rung) = isolate::choose(isolate::RUNGS, &facts) else { return refuse(R::NoRung, None) };
        // The files it left uncommitted (unknown counts as uncommitted: the status may be late).
        let files: Vec<kaava_ipc::IsolateFile> =
            self.links.radar.touched_files(id).into_iter().filter(|f| f.dirty != Some(false)).map(|f| kaava_ipc::IsolateFile { path: f.path, also_by: f.also_by }).collect();
        let brief = self.brief(id).ok();
        let (base, _) = crate::git::head_and_branch(&plan.root);
        let branch = claude_agent::worktree::branch(&plan.name);
        let (from, name_of) = (format!("S{id:02}"), |s: SessionId| format!("S{s:02}"));
        let prompt = isolate::prompt(&isolate::PromptFacts {
            from: &from,
            shared: &folder,
            name: &plan.name,
            branch: &branch,
            last_prompt: brief.as_ref().and_then(|b| b.last_prompt.as_deref()),
            files: &files,
            name_of: &name_of,
        });
        let plan_id = format!("{id}-{}", self.isolate_seq.fetch_add(1, Ordering::SeqCst));
        let worktree = claude_agent::worktree::folder(&plan.root, &plan.name).to_string_lossy().into_owned();
        self.isolate_plans.lock().unwrap().insert(id, IsolatePlanned { plan_id: plan_id.clone(), name: plan.name.clone() });
        ServerMsg::IsolatePlan { session_id: id, plan_id, rung, name: plan.name, branch, base, folder: worktree, shared: folder, files, prompt }
    }

    /// **Isolate** ([`kaava_ipc::ClientMsg::Isolate`]), rung 3, on the user's click in the
    /// preview: the checks again, then a fresh `claude --worktree <name>` in the session's folder
    /// (`worktree.rs` builds the flag; nothing else is added), whose first message is `prompt`
    /// exactly as the user left it, held by the composer until the new tab is linked and Idle
    /// (MC7, then MC2). To `sink`: `spawned`, `isolate_pending` (`starting`), the prompt's receipts
    /// (id `isolate-<plan id>`), then `isolated` once the new tab's link is seen in its worktree
    /// (or `isolate_pending` with why not). The old session is left exactly as it is. A plan that
    /// isn't the latest, or whose name was taken since, is refused `stale`; a refusal starts nothing.
    pub fn isolate(&self, id: SessionId, plan_id: &str, prompt: &str, sink: &Arc<Backlog>) -> Result<()> {
        use crate::radar::isolate;
        use kaava_ipc::{IsolateRefusal as R, ServerMsg};
        let refuse = |reason, detail: Option<String>| _ = sink.send(ServerMsg::IsolateRefused { session_id: id, reason, detail });
        let planned = self.isolate_plans.lock().unwrap().get(&id).cloned();
        let Some(planned) = planned.filter(|p| p.plan_id == plan_id) else {
            refuse(R::Stale, None);
            return Ok(());
        };
        // The prompt as the user left it, checked as the composer will (nothing starts for a bad one).
        compose::paste(prompt).map_err(|e| anyhow!("isolate: {e}"))?;
        let Some((facts, folder, (cols, rows))) = self.isolate_facts(id) else {
            refuse(R::NoSession, None);
            return Ok(());
        };
        if let Err(r) = isolate::check(&facts) {
            refuse(r, None);
            return Ok(());
        }
        let Some(folder) = folder else {
            refuse(R::NotARepo, None);
            return Ok(());
        };
        // The tab's own profile, as Resume's (AP7): the same account in its own copy.
        let profile = self.tab_profile(id).map_err(|name| anyhow!("isolate: its profile {name} is gone"))?;
        let (spec, keys) = crate::programs::spawn_spec_profiled(Program::Claude, Some(folder.clone()), cols.max(20), rows.max(5), profile.as_ref(), &self.secrets()).map_err(|e| anyhow!(e))?;
        match claude_agent::worktree::plan(std::path::Path::new(&folder), id, "", spec.env.as_ref()) {
            Ok(p) if p.name == planned.name => {}
            Ok(_) => {
                refuse(R::Stale, None);
                return Ok(());
            }
            Err(e) => {
                refuse(isolate::refused(&e), Some(e.to_string()));
                return Ok(());
            }
        }
        self.isolate_plans.lock().unwrap().remove(&id);
        let root = claude_agent::worktree::repo_root(std::path::Path::new(&folder)).unwrap_or_default();
        let info = self.spawn_linked(Program::Claude, spec, None, Some(Isolation::For(Some(id), "")), None, crate::profiles::Launch::new(profile.as_ref(), keys))?;
        let new = info.session_id;
        let worktree = info.worktree.clone().unwrap_or_else(|| claude_agent::worktree::info(&planned.name));
        sink.send(ServerMsg::Spawned { session: info });
        sink.send(ServerMsg::IsolatePending { session_id: id, new_session_id: Some(new), reason: kaava_ipc::IsolatePending::Starting });
        self.links.watch_isolation(IsolateWatch {
            from: id,
            new,
            folder: claude_agent::worktree::folder(&root, &worktree.name),
            branch: worktree.branch,
            sink: Arc::clone(sink),
            last: Some(kaava_ipc::IsolatePending::Starting),
        });
        self.compose(&format!("isolate-{plan_id}"), &[new], prompt, true, sink)
    }

    #[cfg(test)]
    fn between(&self) {
        if let Some(f) = self.between.lock().unwrap().as_ref() {
            f(&self.sessions);
        }
    }

    /// Resizes the session's terminal state (after the output held so far: see the module docs),
    /// then its console, both to the size [`session_size`] makes of the one asked for. While a phone
    /// holds the size it is only kept, for when the PC has it back: what the size is, to tell.
    pub fn resize(&self, id: SessionId, cols: u16, rows: u16) -> Result<Option<kaava_ipc::ServerMsg>> {
        let (cols, rows) = session_size(cols, rows)?;
        let _one = self.views.sizing.lock().unwrap();
        let handles = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            let handles = match &s.pty {
                Pty::Running(h) => Arc::clone(h),
                Pty::Starting { .. } => bail!("session {id} is still starting"),
                Pty::Released => bail!("session {id} has exited"),
            };
            if let Some(h) = &mut s.hold {
                h.pc = (cols, rows);
                let (cols, rows) = s.size;
                return Ok(Some(kaava_ipc::ServerMsg::Sized { session_id: id, cols, rows, phone: true }));
            }
            s.resize_engine(cols, rows, Instant::now());
            s.size = (cols, rows);
            handles
        };
        // See `PtyHandles`: never with `sessions` held.
        handles.resize(cols, rows).map(|()| None)
    }

    /// Ends a live session as closing a Windows Terminal tab does, and returns at once (see
    /// [`PtyHandles::kill`]); `Exited` follows when it is over. Removes an exited session.
    pub fn kill(&self, id: SessionId) -> Result<()> {
        let handles = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            // Kaava ends it: its exit is no failure (the trigger feed). One already ended has
            // nothing left to raise.
            if !matches!(s.pty, Pty::Released) {
                self.links.triggers.killed(id);
                s.killed = true;
            }
            match &mut s.pty {
                Pty::Starting { kill_requested } => {
                    *kill_requested = true; // `spawn` kills it as soon as the handles exist
                    return Ok(());
                }
                Pty::Running(h) => Arc::clone(h),
                Pty::Released => {
                    let removed = map.remove(&id);
                    self.watchers.forget(id);
                    self.links.spy.removed(id);
                    self.links.cards.gone(id);
                    self.links.radar.removed(id);
                    self.links.hooks.ended(id);
                    self.links.remote.forget(id);
                    if let Some(Session { store: Some(store), info: SessionInfo { key: Some(key), .. }, .. }) = removed {
                        store.submit(move |db| log_failure("a removed session", records::session_removed(db, &key)));
                    }
                    drop(map);
                    self.binders_changed();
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
            // The supervisor's stop ends them: no exit of theirs is a failure (the trigger feed).
            for (id, s) in map.iter_mut() {
                self.links.triggers.killed(*id);
                s.killed = true;
            }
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
    /// Sends `backlog`'s connection every session's signals from now on (`watch_signals`): first,
    /// for each session that has told watchers any, what they were told; then each new message.
    /// Under the `sessions` lock, so none is missed or sent twice.
    pub fn watch_signals(&self, backlog: &Arc<Backlog>) {
        let b = Arc::clone(backlog);
        self.watch_with(|msg| backlog.send(msg), |teller| Watcher::Backlog(b, teller));
    }

    /// As [`Self::watch_signals`], into a channel, every settled message (tests).
    pub fn watch_signals_channel(&self) -> UnboundedReceiver<kaava_ipc::ServerMsg> {
        let (tx, rx) = unbounded_channel();
        let first = tx.clone();
        self.watch_with(move |msg| first.send(msg).is_ok(), |_| Watcher::Channel(tx));
        rx
    }

    /// As [`Self::watch_signals`], into a channel, for a client that shows the session in the
    /// cell it returns (tests; call [`Self::signals_shown`] after changing it, as the server does).
    pub fn watch_signals_client(&self) -> (UnboundedReceiver<kaava_ipc::ServerMsg>, Arc<Mutex<Option<SessionId>>>) {
        let (tx, rx) = unbounded_channel();
        let (first, focus) = (tx.clone(), Arc::new(Mutex::new(None)));
        let cell = Arc::clone(&focus);
        self.watch_with(move |msg| first.send(msg).is_ok(), |teller| Watcher::Client(tx, cell, teller));
        (rx, focus)
    }

    /// A watching client now shows session `id` (its `focus`): a spinner turn held back for it is
    /// sent now if it has waited [`crate::signals::SPINNER_GAP`], and when it has otherwise.
    pub fn signals_shown(&self, id: SessionId) {
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
            s.pump_signals_for(Instant::now(), true);
        }
    }

    fn watch_with(&self, mut send: impl FnMut(kaava_ipc::ServerMsg) -> bool, watcher: impl FnOnce(Teller) -> Watcher) {
        let map = self.sessions.lock().unwrap();
        let mut ids: Vec<&SessionId> = map.keys().collect();
        ids.sort();
        let (mut teller, now) = (Teller::default(), Instant::now());
        for id in ids {
            let s = &map[id];
            if let Some(facts) = s.settler.sent().filter(|_| s.info.alive) {
                send(signals_msg(*id, facts, false));
                teller.prime(*id, facts, now);
            }
        }
        self.watchers.add(watcher(teller));
    }

    /// Every session but those still starting, and but those restored from the state database (a
    /// client that has not asked for them, a protocol-v1 one among them, never sees them).
    pub fn list(&self) -> Vec<SessionInfo> {
        self.list_filtered(false)
    }

    /// As [`Self::list`], with the restored sessions (a client that sent `load_state`).
    pub fn list_with_restored(&self) -> Vec<SessionInfo> {
        self.list_filtered(true)
    }

    fn list_filtered(&self, restored: bool) -> Vec<SessionInfo> {
        let mut v: Vec<_> =
            self.sessions.lock().unwrap().values().filter(|s| !s.is_starting() && (restored || s.info.restored.is_none())).map(|s| s.info.clone()).collect();
        v.sort_by_key(|s| s.session_id);
        v
    }

    // ---- Project binders (their plan, Task 4) ----

    /// `hook` is called (on the thread that changed it, no lock held) each time a session starts
    /// or is removed: the binders' membership pass is due. Set once.
    pub fn binders_on(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.binders_hook.set(hook);
    }

    fn binders_changed(&self) {
        if let Some(h) = self.binders_hook.get() {
            h();
        }
    }
}

/// The timeline's hub asks the manager (timeline::hub::Host).
// The push channels' and `watch_triggers`' view of the sessions (the phone companion plan, Part 1).
impl crate::notify::Host for SessionManager {
    /// Under the sessions' lock, so no settled change falls between the seed and the sink.
    fn watch_triggers(&self, sink: crate::notify::triggers::Sink) -> u64 {
        let map = self.sessions.lock().unwrap();
        let seed: Vec<_> = map.values().filter(|s| s.info.alive && s.links.is_some()).map(|s| (s.info.session_id, crate::agents::phase_of(&s.info, s.settler.settled().0))).collect();
        self.links.triggers.add(sink, &seed, claude_agent::clock::now_ms())
    }

    fn unwatch_triggers(&self, token: u64) {
        self.links.triggers.remove(token);
    }

    fn push_facts(&self, id: SessionId) -> Option<crate::notify::TabFacts> {
        let (cwd, key) = {
            let map = self.sessions.lock().unwrap();
            let s = map.get(&id)?;
            (s.info.cwd.clone(), s.info.key.clone())
        };
        let files = self.links.radar.touched_files(id).into_iter().map(|f| f.path).collect();
        let tests = cwd.as_deref().and_then(|c| self.links.checks.checks(std::path::Path::new(c)).tests).filter(|t| t.session_id == id).and_then(|t| match (t.passed, t.failed) {
            (None, None) => None,
            (p, f) => Some((p.unwrap_or(0), f.unwrap_or(0))),
        });
        // A Needs you's push (the ACP plan's §2.7): what it waits for, the lead's tool, its link.
        let tool = self.links.spy.lead_tool(id);
        let waiting = tool.as_ref().and_then(|t| t.waiting.clone());
        let link = self.links.remote.get(id);
        Some(crate::notify::TabFacts { cwd, key, files, tests, waiting, tool: tool.map(|t| t.name), link })
    }
}

impl timeline::hub::Host for SessionManager {
    fn tabs(&self) -> Vec<timeline::hub::Tab> {
        self.timeline_tabs()
    }
    fn spawn_head(&self, key: &str) -> Option<String> {
        let k = key.to_owned();
        self.store.as_ref()?.exec(move |db| records::session_spawn_git_of(db, &k)).ok()?.0
    }
    fn store(&self) -> Option<Arc<Store>> {
        self.store.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{
        grid::Dimensions,
        index::{Column, Line},
    };
    use tokio::sync::mpsc::error::TryRecvError;

    use crate::signals::spinner_only;

    fn info(id: SessionId) -> SessionInfo {
        SessionInfo { session_id: id, title: format!("S{id:02}"), program: Program::Shell, alive: true, exit_code: None, cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None }
    }

    /// Sessions with no process (only `alive` matters to these tests), each with `subscribers`.
    fn sessions_without_process(of: impl IntoIterator<Item = (SessionId, Vec<(u64, Subscriber)>)>) -> Sessions {
        let sessions: Sessions = Arc::default();
        add_sessions(&sessions, of);
        sessions
    }

    fn add_sessions(sessions: &Sessions, of: impl IntoIterator<Item = (SessionId, Vec<(u64, Subscriber)>)>) {
        for (id, subscribers) in of {
            let mut s = Session::new(info(id), 80, 24, 1024);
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
    fn a_session_size_is_clamped_to_the_maximum_and_an_empty_one_refused() {
        assert_eq!(session_size(120, 30).unwrap(), (120, 30));
        assert_eq!(session_size(MAX_COLS, MAX_ROWS).unwrap(), (1000, 500));
        assert_eq!(session_size(MAX_COLS + 1, 30).unwrap(), (1000, 30));
        assert_eq!(session_size(80, MAX_ROWS + 1).unwrap(), (80, 500));
        assert_eq!(session_size(u16::MAX, u16::MAX).unwrap(), (1000, 500));
        assert_eq!(session_size(1, 1).unwrap(), (1, 1));
        for (cols, rows) in [(0, 30), (120, 0), (0, 0)] {
            let err = session_size(cols, rows).unwrap_err().to_string();
            assert!(err.starts_with(&format!("bad size {cols}x{rows}")), "{err}");
        }
    }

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
        assert_eq!(rx.try_recv().unwrap(), Event::Exited(1, Some(0), false));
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
        assert_eq!(drain(&mut rx), vec![out(1, "a"), out(1, "b"), Event::Exited(1, Some(3), false)]);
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
        backlog.write(usize::MAX); // their snapshots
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
            map.insert(1, Session::new(info(1), 80, 24, 1024)); // Starting
            let mut exited = Session::new(SessionInfo { alive: false, exit_code: Some(0), ..info(2) }, 80, 24, 1024);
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
        let mut s = Session::new(info(7), 80, 24, 4);
        s.pty = Pty::Released;
        s.scrollback.push(b"abcdef"); // wraps: kept "cdef"
        m.sessions.lock().unwrap().insert(7, s);
        let a = m.attach(7).unwrap();
        assert_eq!(a.replay_frame, kaava_ipc::encode_output(7, b"cdef"));
        assert_eq!(a.snapshot(), b"cdef");
        let backlog = Arc::new(Backlog::new(1, 1));
        let screen = a.screen.expect("no snapshot");
        assert_eq!((screen.cols, screen.rows), (80, 24));
        let lane = m.attach_bounded(7, &backlog).unwrap();
        let n = screen.bytes.len();
        assert!(n > 0);
        assert_eq!((backlog.queued(), backlog.queued_for(&lane)), (n, n), "the snapshot counts toward the backlog");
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
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c\x1b[?0u\x1b[?1u\x1b[?2026;2$y\x1b[4;2$y");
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

    /// Whether OSC 7501 is read no client's terminal knows: the supervisor says so, watched or not, once,
    /// and before the DA1 a program sends after it to learn that nobody will.
    #[test]
    fn the_status_query_is_always_the_supervisors_to_answer() {
        let yes = std::str::from_utf8(vt::STATUS_REPLY).unwrap();
        let ask = b"\x1b]7501;?\x1b\\\x1b[c";
        let timers = Arc::new(Timers::new(true));
        let (sessions, input) = session_with_input(1, []);
        record_output_at(&sessions, &timers, 1, ask, Instant::now());
        assert_eq!(sent_to_program(&input), format!("{yes}\x1b[?1;2c"));
        let (sub, _rx) = subscriber(1);
        let (sessions, input) = session_with_input(1, [sub]);
        record_output_at(&sessions, &timers, 1, ask, Instant::now());
        assert_eq!(sent_to_program(&input), yes, "its client answers the DA1");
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
    /// returned receiver. Hidden attachments are held as soon as the session writes anything
    /// ([`HiddenPolicy::ALWAYS_HOLD`]): what holding does, apart from when.
    fn manager_with_input(cap: usize) -> (SessionManager, mpsc::Receiver<Vec<u8>>) {
        manager_with_policy(cap, HiddenPolicy::ALWAYS_HOLD)
    }

    fn manager_with_policy(cap: usize, policy: HiddenPolicy) -> (SessionManager, mpsc::Receiver<Vec<u8>>) {
        let m = SessionManager::with_policy(cap, policy);
        let mut s = Session::new(info(1), 80, 24, cap);
        (s.pty, s.policy) = (Pty::Released, policy);
        let (tx, rx) = mpsc::channel();
        s.input = Some(tx);
        m.sessions.lock().unwrap().insert(1, s);
        (m, rx)
    }

    /// `None` while it streams; held: `Some` of where its client's terminal is.
    fn held_at(h: &Hidden) -> Option<Option<u64>> {
        let st = h.state.lock().unwrap();
        st.lane.is_none().then_some(st.position)
    }

    /// A plain `attached` of session 1: a snapshot of its 80x24 screen follows.
    const ATTACHED_1: &str = r#"{"type":"attached","session":{"session_id":1,"title":"S01","program":"shell","alive":true,"exit_code":null},"kitty_flags":0,"cols":80,"rows":24}"#;
    /// A plain `attached` with no size: the raw scrollback follows (the session has no engine).
    const ATTACHED_RAW_1: &str = r#"{"type":"attached","session":{"session_id":1,"title":"S01","program":"shell","alive":true,"exit_code":null},"kitty_flags":0}"#;

    /// The snapshot of an 80x24 terminal fed `stream`: what a replay of it is now.
    fn snap(stream: &[u8]) -> String {
        let mut e = Engine::new(80, 24);
        e.feed(stream);
        String::from_utf8(snapshot_of(&mut e)).unwrap()
    }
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
        assert_eq!(backlog.write(usize::MAX), vec![ATTACHED_1.to_string(), format!("1:{}", snap(b""))]);
        let paused = m.pause(1, &backlog, Some(&lane)).unwrap().unwrap();
        assert_eq!(held_at(&paused), None, "held before its session wrote anything");
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"x\x1b[c", t0);
        assert_eq!(held_at(&paused), Some(Some(0)), "the client was written the (empty) replay");
        record_output_at(&m.sessions, &timers, 1, b"y", quiet(t0, 1));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
        assert_eq!(backlog.take_control(), vec![ACTIVITY_1]);
        assert_eq!(backlog.write(usize::MAX), Vec::<String>::new(), "output was queued for a paused tab");
        // Each pause tells once.
        let lane = m.resume(1, &backlog, &paused).unwrap();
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
        let paused = m.pause(1, &backlog, Some(&lane)).unwrap().unwrap();
        assert_eq!(sent_to_program(&input), "\x1b[?0u", "the query dropped with B was not answered (once)");
        assert_eq!(held_at(&paused), Some(Some(4)), "not held at once, or not from what was written");
        record_output_at(&m.sessions, &timers, 1, b"C\x1b[c", quiet(t0, 2));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
        m.resume(1, &backlog, &paused).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ACTIVITY_1.to_string(), CAUGHT_UP_1.into(), "1:B\x1b[?uC\x1b[c".into()]);
        record_output_at(&m.sessions, &timers, 1, b"D\x1b[c", quiet(t0, 3));
        assert_eq!(sent_to_program(&input), "", "live output after the resume is the client's to answer");
        assert_eq!(backlog.write(usize::MAX), vec!["1:D\x1b[c"]);
    }

    /// A resume catches up only when it can, and otherwise sends a snapshot of the screen, from a
    /// reset: the client's position is unknown (it paused before it was written the replay, or
    /// paused a session it was not attached to), the scrollback no longer holds it, or the session
    /// has ended (the client has shown that on the stale screen). The snapshot holds what the raw
    /// scrollback lost (`abc01` here).
    #[test]
    fn a_resume_replays_everything_when_it_cannot_catch_up() {
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        // Paused unattached: no position.
        let (m, _input) = manager_with_input(8);
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        record_output_at(&m.sessions, &timers, 1, b"abc", t0);
        let p = m.pause(1, &backlog, None).unwrap().unwrap();
        assert_eq!(held_at(&p), Some(None));
        assert_eq!(backlog.write(usize::MAX), Vec::<String>::new(), "pausing an unattached session sends nothing");
        m.resume(1, &backlog, &p).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ATTACHED_1.to_string(), format!("1:{}", snap(b"abc"))]);
        // Paused before the replay was written.
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let p = m.pause(1, &backlog, Some(&lane)).unwrap().unwrap();
        assert_eq!(held_at(&p), Some(None), "a client not yet written its replay may not have reset");
        assert_eq!(backlog.write(usize::MAX), Vec::<String>::new(), "the unwritten replay was not dropped");
        // The scrollback (8 bytes) no longer holds the position.
        record_output_at(&m.sessions, &timers, 1, b"0123456789", quiet(t0, 1));
        p.state.lock().unwrap().position = Some(3);
        let lane = m.resume(1, &backlog, &p).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ACTIVITY_1.to_string(), ATTACHED_1.into(), format!("1:{}", snap(b"abc0123456789"))]);
        // Ended.
        let p = m.pause(1, &backlog, Some(&lane)).unwrap().unwrap();
        assert_eq!(held_at(&p), Some(Some(13)));
        record_exit(&m.sessions, 1, Some(7));
        assert_eq!(backlog.take_control(), vec![EXITED_7], "a paused tab was not told of the exit");
        let lane = m.resume(1, &backlog, &p).unwrap();
        // Pausing it again changes nothing: its lane delivers the rest and the exit, once.
        assert!(m.pause(1, &backlog, Some(&lane)).unwrap().is_none(), "an ended session's lane was hidden");
        let written = backlog.write(usize::MAX);
        assert!(written[0].contains(r#""alive":false"#) && !written[0].contains("catch_up"), "{written:?}");
        assert_eq!(written[1..], [format!("1:{}", snap(b"abc0123456789")), EXITED_7.into()]);
        assert_eq!(backlog.take_control(), Vec::<String>::new(), "the exit was told again");
        // Pausing a session that has ended and is not attached here tells the client at once.
        m.pause(1, &backlog, None).unwrap();
        assert_eq!(backlog.take_control(), vec![EXITED_7]);
    }

    const EXITED_7: &str = r#"{"type":"exited","session_id":1,"exit_code":7}"#;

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

    /// A connection that drops (its socket fails: `Backlog::abandon`) takes with it the output
    /// queued for it unwritten. The queries in it are answered by the supervisor, each once:
    /// whether the session next writes (and finds the lane stale) or the connection detaches first.
    #[test]
    fn queries_a_dropped_connection_never_wrote_are_answered_once() {
        for session_writes_first in [true, false] {
            let (m, input) = manager_with_input(1024);
            let timers = Arc::new(Timers::new(true));
            let backlog = Arc::new(Backlog::new(1 << 20, 1));
            let lane = m.attach_bounded(1, &backlog).unwrap();
            backlog.write(usize::MAX);
            let t0 = Instant::now();
            record_output_at(&m.sessions, &timers, 1, b"x\x1b[c", t0);
            record_output_at(&m.sessions, &timers, 1, b"\x1b[?u", quiet(t0, 1));
            assert_eq!(sent_to_program(&input), "", "answered although a client was to receive it");
            backlog.abandon();
            if session_writes_first {
                record_output_at(&m.sessions, &timers, 1, b"y", quiet(t0, 2));
                assert_eq!(sent_to_program(&input), "\x1b[?1;2c\x1b[?0u", "not answered when the session found the lane gone");
                m.detach(1, lane.id());
            } else {
                m.detach(1, lane.id());
                assert_eq!(sent_to_program(&input), "\x1b[?1;2c\x1b[?0u", "not answered when the connection let go");
                record_output_at(&m.sessions, &timers, 1, b"y", quiet(t0, 2));
            }
            assert_eq!(sent_to_program(&input), "", "answered twice ({session_writes_first})");
        }
    }

    // Hidden attachments under the real policy: streamed while light, held while heavy.

    /// The default policy without its startup grace (the session started long ago).
    const LIGHT: HiddenPolicy = HiddenPolicy { rate: HIDDEN_RATE, burst: HIDDEN_BURST, hold_off: HIDDEN_HOLD_OFF, grace: Duration::ZERO };

    /// What a client's terminal holds of session 1, rebuilt from what the writer sends as the UI
    /// handles it (session.ts): `Attached` starts over with the frame after it, unless it is a
    /// catch-up, whose frame is appended; live output is appended.
    #[derive(Default)]
    struct Term {
        bytes: String,
        next: Option<bool>,
        catch_ups: usize,
        replays: usize,
        /// Live output (the client's to answer), apart from replays and catch-ups.
        live: String,
    }

    impl Term {
        fn take(&mut self, written: Vec<String>) {
            for m in written {
                if let Some(data) = m.strip_prefix("1:") {
                    match self.next.take() {
                        Some(true) => {
                            self.catch_ups += 1;
                            self.bytes.push_str(data);
                        }
                        Some(false) => {
                            self.replays += 1;
                            self.bytes = data.to_string();
                        }
                        None => {
                            self.bytes.push_str(data);
                            self.live.push_str(data);
                        }
                    }
                } else if m.contains(r#""type":"attached""#) {
                    self.next = Some(m.contains(r#""catch_up":true"#));
                }
            }
        }
    }

    /// The reviewer's case: start a program, switch away during its startup. A hidden session
    /// that writes little streams on to its client, whose terminal answers every query in it
    /// (CPR, the colours, DECRQM, DA1: the supervisor could answer only some, and CPR not at all);
    /// the supervisor answers none. The client is told once that output came.
    #[test]
    fn a_hidden_quiet_session_streams_on_and_its_client_answers_the_queries() {
        let (m, input) = manager_with_policy(1 << 20, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        let queries = ["\x1b[6n", "\x1b]11;?\x07", "\x1b[?2026$p", "\x1b[c", "\x1b[?u"];
        for (i, q) in queries.iter().enumerate() {
            let at = quiet(t0, i as u32 + 1);
            record_output_at(&m.sessions, &timers, 1, format!("{}{q}", "x".repeat(1000)).as_bytes(), at);
        }
        assert_eq!(held_at(&hidden), None, "a session writing 1 KiB every 10 ms was held");
        assert_eq!(sent_to_program(&input), "", "the supervisor answered a query its client received");
        assert_eq!(m.answered_bytes(1), Some(0));
        let written = backlog.write(usize::MAX);
        assert_eq!(written.iter().filter(|w| *w == ACTIVITY_1).count(), 1, "{written:?}");
        let mut term = Term::default();
        term.take(written);
        assert_eq!(term.live.matches("x".repeat(1000).as_str()).count(), 5, "not every chunk reached the client live");
        assert!(queries.iter().all(|q| term.live.contains(q)));
    }

    /// A hidden session that floods is held: past its burst and the rate, its output is no longer
    /// queued for the client, and the supervisor answers the queries in it, once each. The hold
    /// comes at the chunk that went over: it and all after it are the supervisor's.
    #[test]
    fn a_hidden_flooding_session_is_held_and_the_supervisor_answers_for_it() {
        let (m, input) = manager_with_policy(1 << 22, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        // 16 KiB every 2 ms: 8 MiB/s. The 64 KiB bucket lasts four chunks (and what 8 ms refill).
        let chunk = |i: usize| format!("{:016384}", i).into_bytes();
        let (mut held_from, mut term) = (None, Term::default());
        for i in 0..20 {
            let mut bytes = chunk(i);
            bytes.extend_from_slice(b"\x1b[c");
            record_output_at(&m.sessions, &timers, 1, &bytes, t0 + 2 * MS * (i as u32 + 1));
            term.take(backlog.write(usize::MAX)); // a client that keeps up
            if held_from.is_none() && held_at(&hidden).is_some() {
                held_from = Some(i);
            }
        }
        assert_eq!(held_from, Some(4), "held at the wrong chunk");
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c".repeat(16), "the queries the client was not sent were not answered once each");
        assert_eq!(term.live.len(), 4 * (16384 + 3), "output after the hold was queued for the client");
        assert_eq!(held_at(&hidden), Some(Some(4 * (16384 + 3))), "the client's position is not the end of what it was written");
    }

    /// Back from held: once the session has stayed under the rate for the hold-off, its next output
    /// catches the client up (exactly what it missed, as a catch-up) and goes on live after it.
    /// What the client's terminal holds is the session's stream byte for byte. Under the rate but
    /// within the hold-off it stays held.
    #[test]
    fn a_held_session_streams_again_once_light_for_the_hold_off_and_loses_nothing() {
        let (m, input) = manager_with_policy(1 << 22, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let mut term = Term::default();
        term.take(backlog.write(usize::MAX));
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        let mut stream = String::new();
        let mut put = |at: Instant, s: String| {
            record_output_at(&m.sessions, &timers, 1, s.as_bytes(), at);
            stream.push_str(&s);
        };
        // Nine chunks of 32 KiB: 32 MiB/s, and what the client misses stays under CATCH_UP_MAX.
        for i in 0..9u32 {
            put(t0 + MS * (i + 1), format!("{:032768}", i));
            if i == 1 {
                term.take(backlog.write(70_000)); // the client is written some of it
            }
        }
        assert!(held_at(&hidden).is_some(), "a flood was not held");
        let flood_end = t0 + 9 * MS;
        put(flood_end + HIDDEN_HOLD_OFF / 2, "light, but too soon\x1b[c".into());
        assert!(held_at(&hidden).is_some(), "streamed again before the hold-off");
        assert_eq!(sent_to_program(&input).matches("\x1b[?1;2c").count(), 1, "the supervisor did not answer the held query");
        put(flood_end + HIDDEN_HOLD_OFF + MS, "light again\x1b[c".into());
        assert_eq!(held_at(&hidden), None, "not streamed again after the hold-off");
        assert_eq!(sent_to_program(&input), "", "the supervisor answered a query its client is sent live");
        put(flood_end + HIDDEN_HOLD_OFF + 20 * MS, "and on".into());
        term.take(backlog.write(usize::MAX));
        assert_eq!((term.replays, term.catch_ups), (1, 1), "not one replay (the attach) and one catch-up");
        // After the attach's snapshot of the empty screen: the stream, byte for byte.
        let after = term.bytes.strip_prefix(&snap(b"")).expect("the attach was not a snapshot");
        assert_eq!(after.len(), stream.len());
        assert!(after == stream, "the client's terminal is not the session's stream");
        assert!(term.live.ends_with("light again\x1b[cand on"), "the output that brought it back was not live");
    }

    /// The same, when the client missed more than [`CATCH_UP_MAX`] while held: it comes back with
    /// a snapshot (a plain `attached` with the screen's size), not a catch-up, and its terminal
    /// then holds what one fed the whole stream holds.
    #[test]
    fn a_held_tab_that_missed_more_than_catch_up_max_comes_back_with_a_snapshot() {
        let (m, _input) = manager_with_policy(1 << 22, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let mut term = Term::default();
        term.take(backlog.write(usize::MAX));
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        let mut stream = String::new();
        let mut put = |at: Instant, s: String| {
            record_output_at(&m.sessions, &timers, 1, s.as_bytes(), at);
            stream.push_str(&s);
        };
        for i in 0..10u32 {
            put(t0 + MS * (i + 1), format!("line {i}\r\n{:032768}\r\n", i)); // 32 MiB/s: 320 KiB missed
        }
        assert!(held_at(&hidden).is_some(), "a flood was not held");
        put(t0 + 10 * MS + HIDDEN_HOLD_OFF + MS, "light again".into());
        assert_eq!(held_at(&hidden), None, "not streamed again after the hold-off");
        let written = backlog.write(usize::MAX);
        let attached = written.iter().rposition(|w| w.contains(r#""type":"attached""#)).expect("no attached");
        assert_eq!(written[attached], ATTACHED_1, "not a plain attached with the snapshot's size");
        term.take(written);
        assert_eq!((term.replays, term.catch_ups), (2, 0), "not the attach's snapshot and the comeback's");
        assert_eq!(term.bytes.strip_suffix("light again").map(str::to_string), Some(snap(stream.strip_suffix("light again").unwrap().as_bytes())));
        assert_eq!(snap(term.bytes.as_bytes()), snap(stream.as_bytes()), "the client's terminal differs from the session's");
    }

    /// A tab hidden and held is caught up when shown (`resume`) if what it missed fits in
    /// [`CATCH_UP_MAX`], and sent a snapshot otherwise; at exactly the limit, still a catch-up.
    #[test]
    fn a_resume_is_a_catch_up_up_to_catch_up_max_and_a_snapshot_past_it() {
        for (missed, catch_up) in [(CATCH_UP_MAX as usize, true), (CATCH_UP_MAX as usize + 1, false)] {
            let (m, _input) = manager_with_input(1 << 22);
            let timers = Arc::new(Timers::new(true));
            let backlog = Arc::new(Backlog::new(1 << 26, 1));
            let lane = m.attach_bounded(1, &backlog).unwrap();
            backlog.write(usize::MAX);
            let t0 = Instant::now();
            record_output_at(&m.sessions, &timers, 1, b"seen\r\n", t0);
            backlog.write(usize::MAX);
            let hidden = m.pause(1, &backlog, Some(&lane)).unwrap().unwrap();
            let body = format!("{}\r\n", "m".repeat(missed - 2));
            record_output_at(&m.sessions, &timers, 1, body.as_bytes(), quiet(t0, 1));
            assert!(held_at(&hidden).is_some());
            m.resume(1, &backlog, &hidden).unwrap();
            let written: Vec<String> = backlog.write(usize::MAX).into_iter().filter(|w| *w != ACTIVITY_1).collect();
            if catch_up {
                assert_eq!(written, vec![CAUGHT_UP_1.to_string(), format!("1:{body}")], "{missed} missed");
            } else {
                assert_eq!(written, vec![ATTACHED_1.to_string(), format!("1:{}", snap(format!("seen\r\n{body}").as_bytes()))], "{missed} missed");
            }
        }
    }

    /// Every query gets exactly one reply across the transitions, wherever it falls: written
    /// before a hold (the client), queued unwritten at the hold (the supervisor, at the hold), in
    /// the chunk that brings the hold (the supervisor), while held (the supervisor), in the catch-up
    /// (nobody: answered already), in the chunk that brings the attachment back (the client).
    #[test]
    fn a_query_on_either_side_of_a_transition_gets_exactly_one_reply() {
        let (m, input) = manager_with_policy(1 << 22, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let mut term = Term::default();
        term.take(backlog.write(usize::MAX));
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        let big = |q: &str| format!("{}{q}", "f".repeat(40 << 10));
        record_output_at(&m.sessions, &timers, 1, big("\x1b[?u").as_bytes(), t0 + MS); // written
        term.take(backlog.write(usize::MAX));
        record_output_at(&m.sessions, &timers, 1, b"queued\x1b[?2026$p", t0 + 2 * MS); // unwritten at the hold
        record_output_at(&m.sessions, &timers, 1, big("\x1b[c").as_bytes(), t0 + 3 * MS); // brings the hold
        assert!(held_at(&hidden).is_some());
        assert_eq!(sent_to_program(&input), "\x1b[?2026;2$y\x1b[?1;2c", "not answered once each, in order");
        record_output_at(&m.sessions, &timers, 1, b"held\x1b[?1$p", t0 + 4 * MS);
        assert_eq!(sent_to_program(&input), "\x1b[?1;2$y");
        let back = t0 + 3 * MS + HIDDEN_HOLD_OFF;
        record_output_at(&m.sessions, &timers, 1, b"back\x1b[?u", back);
        assert_eq!(held_at(&hidden), None);
        assert_eq!(sent_to_program(&input), "", "the supervisor answered what the client is sent live");
        term.take(backlog.write(usize::MAX));
        // The client answers the queries in its live output: the first and the last.
        assert_eq!(term.live.matches("\x1b[?u").count(), 2);
        assert!(!term.live.contains("\x1b[c") && !term.live.contains("$p"), "a query the supervisor answered was sent live: {:?}", &term.live[term.live.len() - 20..]);
        assert_eq!(m.answered_bytes(1), Some(("\x1b[?2026;2$y\x1b[?1;2c\x1b[?1;2$y").len() as u64));
    }

    /// For its first seconds a session streams to hidden attachments whatever it writes (a
    /// program starting up asks its queries then); past the grace, a flood is held.
    #[test]
    fn a_new_session_streams_to_hidden_attachments_through_its_startup_grace() {
        let (m, input) = manager_with_policy(1 << 22, HiddenPolicy::default());
        let t0 = m.sessions.lock().unwrap()[&1].started;
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 28, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        backlog.write(usize::MAX);
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        // 64 KiB every 10 ms: 6.4 MiB/s, a query in each.
        let mut at = t0;
        while at < t0 + STARTUP_GRACE - 10 * MS {
            at += 10 * MS;
            record_output_at(&m.sessions, &timers, 1, format!("{}\x1b[c", "s".repeat(64 << 10)).as_bytes(), at);
            backlog.write(usize::MAX);
        }
        assert_eq!(held_at(&hidden), None, "held during the startup grace");
        assert_eq!(sent_to_program(&input), "");
        record_output_at(&m.sessions, &timers, 1, format!("{}\x1b[c", "s".repeat(64 << 10)).as_bytes(), t0 + STARTUP_GRACE);
        assert!(held_at(&hidden).is_some(), "a flood past the grace was not held");
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
    }

    /// A hidden attachment that is overrun while streaming is held from there, from where its
    /// client's terminal is; it streams again once light, with exactly what it missed.
    #[test]
    fn a_hidden_attachment_overrun_while_streaming_is_held_and_comes_back_exactly() {
        let (m, input) = manager_with_policy(1 << 20, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(16, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let mut term = Term::default();
        term.take(backlog.write(usize::MAX));
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        record_output_at(&m.sessions, &timers, 1, b"0123456789", quiet(t0, 1));
        term.take(backlog.write(4));
        record_output_at(&m.sessions, &timers, 1, b"ABCDEFGHIJ", quiet(t0, 2)); // queued
        record_output_at(&m.sessions, &timers, 1, b"abcdef\x1b[c", quiet(t0, 3)); // over the cap of 16
        assert_eq!(held_at(&hidden), Some(Some(10)), "not held from what the client was written");
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
        m.lane_dropped(1, &lane); // the connection's report: nothing more to do, or answer
        assert_eq!(sent_to_program(&input), "");
        record_output_at(&m.sessions, &timers, 1, b"!", quiet(t0, 4));
        assert_eq!(held_at(&hidden), None);
        term.take(backlog.write(usize::MAX));
        assert_eq!((term.bytes.strip_prefix(&snap(b"")), term.catch_ups), (Some("0123456789ABCDEFGHIJabcdef\x1b[c!"), 1));
    }

    /// Overrun by another session's output (it held the connection's biggest share): the
    /// connection's report holds the hidden attachment at once, from where its client is, and
    /// answers what its lane dropped, before the session writes again.
    #[test]
    fn a_hidden_attachment_overrun_by_another_session_is_held_by_the_report() {
        let (m, input) = manager_with_policy(1 << 20, LIGHT);
        add_sessions(&m.sessions, [(2, vec![])]);
        m.sessions.lock().unwrap().get_mut(&2).unwrap().info.alive = true;
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(16, 1));
        let (one, _two) = (m.attach_bounded(1, &backlog).unwrap(), m.attach_bounded(2, &backlog).unwrap());
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&one), t0).unwrap().unwrap();
        record_output_at(&m.sessions, &timers, 1, b"abc", quiet(t0, 1));
        backlog.write(usize::MAX);
        record_output_at(&m.sessions, &timers, 1, b"0123456789\x1b[c", quiet(t0, 2));
        record_output_at(&m.sessions, &timers, 2, b"wxyz", quiet(t0, 3)); // 17 > 16: overruns session 1
        assert!(one.is_stale());
        m.lane_dropped(1, &one);
        assert_eq!(held_at(&hidden), Some(Some(3)));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c");
    }

    /// A hidden tab closed (or its connection gone) while it streamed: its lane is closed, and the
    /// queries in what it held unwritten are answered, once. Its session writes nothing more to it.
    #[test]
    fn detaching_a_hidden_tab_closes_its_lane_and_answers_what_it_dropped() {
        let (m, input) = manager_with_policy(1 << 20, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        record_output_at(&m.sessions, &timers, 1, b"x\x1b[c", quiet(t0, 1));
        assert_eq!((sent_to_program(&input).as_str(), backlog.queued_for(&lane)), ("", 4));
        m.detach_hidden(1, &hidden);
        assert_eq!((sent_to_program(&input).as_str(), backlog.queued_for(&lane)), ("\x1b[?1;2c", 0));
        assert!(lane.is_stale());
        record_output_at(&m.sessions, &timers, 1, b"\x1b[c", quiet(t0, 2));
        assert_eq!(sent_to_program(&input), "\x1b[?1;2c", "no client receives it now");
        assert_eq!(m.subscriber_count(1), 0);
        m.detach_hidden(1, &hidden);
        assert_eq!(sent_to_program(&input), "", "answered twice");
    }

    /// Shown again (`resume`): one that streamed while hidden goes on in its lane, after what is
    /// queued there, answered by `Attached` (catch-up) and an empty frame; it is a live attachment
    /// again (held no more, whatever its session writes).
    #[test]
    fn a_tab_that_streamed_while_hidden_is_shown_without_a_new_lane() {
        let (m, input) = manager_with_policy(1 << 20, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        assert!(lane.lingers(), "a lane streaming a hidden tab does not linger");
        record_output_at(&m.sessions, &timers, 1, b"queued", quiet(t0, 1));
        let shown = m.resume(1, &backlog, &hidden).unwrap();
        assert!(Arc::ptr_eq(&shown, &lane), "a new lane");
        assert!(!shown.lingers(), "a shown tab's lane lingers");
        assert_eq!(backlog.write(usize::MAX), vec![ACTIVITY_1.to_string(), "1:queued".into(), CAUGHT_UP_1.into(), "1:".into()]);
        for i in 0..10u32 {
            record_output_at(&m.sessions, &timers, 1, format!("{}{i}\x1b[c", "s".repeat(64 << 10)).as_bytes(), quiet(t0, 2) + MS * i);
        }
        assert!(!shown.is_stale(), "a shown tab was held");
        assert_eq!(sent_to_program(&input), "");
        assert_eq!(backlog.take_control(), Vec::<String>::new(), "told of activity once shown");
    }

    /// A tab restored hidden (paused without being attached) has nothing on its screen: it gets
    /// nothing while its session is quiet, and at the session's next light output, the whole
    /// scrollback (from a reset) and then live output.
    #[test]
    fn a_tab_restored_hidden_is_replayed_at_its_sessions_next_light_output() {
        let (m, input) = manager_with_policy(1 << 20, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"history", t0);
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let hidden = m.pause_at(1, &backlog, None, quiet(t0, 1)).unwrap().unwrap();
        assert_eq!(backlog.write(usize::MAX), Vec::<String>::new());
        record_output_at(&m.sessions, &timers, 1, b"\x1b[c", quiet(t0, 2));
        assert_eq!(held_at(&hidden), None);
        assert!(hidden.state.lock().unwrap().lane.as_ref().unwrap().lingers(), "the lane a hidden tab streams in again does not linger");
        assert_eq!(backlog.write(usize::MAX), vec![ATTACHED_1.to_string(), format!("1:{}", snap(b"history")), ACTIVITY_1.into(), "1:\x1b[c".into()]);
        assert_eq!(sent_to_program(&input), "", "the client is sent the query live");
    }

    /// A held attachment brought back by a chunk that changes the kitty flags: the catch-up's
    /// `Attached` carries the flags as of its end (before the chunk), and the change follows it.
    #[test]
    fn a_catch_up_brought_by_a_kitty_change_carries_the_flags_of_its_own_end() {
        let (m, _input) = manager_with_policy(1 << 22, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        backlog.write(usize::MAX);
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        record_output_at(&m.sessions, &timers, 1, "f".repeat(200 << 10).as_bytes(), t0 + MS);
        assert!(held_at(&hidden).is_some());
        record_output_at(&m.sessions, &timers, 1, b"a\x1b[>5ub", t0 + MS + HIDDEN_HOLD_OFF);
        let written = backlog.write(usize::MAX);
        let attached = written.iter().position(|w| w.contains("catch_up")).expect("no catch-up");
        assert!(written[attached].contains(r#""kitty_flags":0"#), "{}", written[attached]);
        assert_eq!(written[attached + 2..], ["1:a\x1b[>5u".to_string(), r#"{"type":"kitty","session_id":1,"flags":5}"#.into(), "1:b".into()]);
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

    // The session's engine (headless VT).

    /// A small deterministic generator (xorshift64*), for the seeded tests here.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn snapshot_of(e: &mut Engine) -> Vec<u8> {
        let mut out = Vec::new();
        e.settle();
        e.snapshot(&mut out);
        out
    }

    /// The session's own engine's snapshot (it must have one).
    fn session_snapshot(sessions: &Sessions, id: SessionId) -> Vec<u8> {
        snapshot_of(sessions.lock().unwrap().get_mut(&id).unwrap().engine.as_mut().expect("the session has no engine"))
    }

    /// Output with what the engine keeps and the session splits at: text, colours, cursor moves,
    /// erases, line wraps, multi-byte characters, kitty pushes and pops, queries, the alternate
    /// screen; enough lines that some go to the cold history.
    fn varied_output(rng: &mut Rng) -> Vec<u8> {
        let mut out = Vec::new();
        for n in 0..4_000 {
            let piece: String = match rng.below(40) {
                0 => format!("\x1b[3{}mline {n} ─ é\x1b[0m\r\n", rng.below(8)),
                1 => format!("\x1b[>{}u{n}\x1b[<u\r\n", rng.below(32)),
                2 => format!("\x1b[{};{}Hat {n}", 1 + rng.below(24), 1 + rng.below(80)),
                3 => format!("{}\r\n", "w".repeat(80 + rng.below(100) as usize)),
                4 => "\x1b[2K\x1b[1A\x1b[J".to_string(),
                5 => format!("\x1b[c\x1b[?u q{n}\r\n"),
                6 => format!("\x1b[?1049hfull screen {n}\x1b[?1049l\r\n"),
                7 => format!("\x1b]2;title {n}\x07\x1b[?2004h\x1b[?25l"),
                _ => format!("plain {n}\r\n"),
            };
            out.extend_from_slice(piece.as_bytes());
        }
        out
    }

    /// Whatever pieces the output arrives in (one byte to many lines, merged by the coalescer or
    /// sent alone, split at kitty changes), the engine ends up exactly as one fed the whole stream
    /// at once: every delivered byte is fed, once.
    #[test]
    fn the_engine_sees_every_delivered_byte_once() {
        for seed in 1..=8u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
            let stream = varied_output(&mut rng);
            let (sub, mut rx) = subscriber(1);
            let sessions = live_session_without_process(1, [sub]);
            let timers = Arc::new(Timers::new(true));
            let mut now = Instant::now();
            let mut at = 0;
            while at < stream.len() {
                let most = if rng.below(4) == 0 { 4_000 } else { 40 };
                let end = (at + 1 + rng.below(most) as usize).min(stream.len());
                // Back to back (merged) or after a quiet moment (sent alone).
                now += if rng.below(3) == 0 { 10 * MS } else { 50 * US };
                fire_due(&sessions, &timers, now);
                record_output_at(&sessions, &timers, 1, &stream[at..end], now);
                at = end;
            }
            sessions.lock().unwrap().get_mut(&1).unwrap().flush(now);
            let events = drain(&mut rx);
            let pieces = events.iter().filter(|e| matches!(e, Event::Output(..))).count();
            let delivered: Vec<u8> = events.into_iter().flat_map(|e| if let Event::Output(_, c) = e { c.to_vec() } else { Vec::new() }).collect();
            assert!(delivered == stream, "seed {seed}: the subscriber did not get the stream");
            assert!(pieces > 100, "seed {seed}: only {pieces} pieces");
            let mut whole = Engine::new(80, 24);
            whole.feed(&stream);
            assert!(whole.cold().line_count() > 0, "nothing went to the cold history: {} bytes, {} hot", whole.cold().len(), whole.term().grid().history_size());
            let (got, want) = (session_snapshot(&sessions, 1), snapshot_of(&mut whole));
            assert!(got == want, "seed {seed}: the session's engine differs ({} bytes, against {})", got.len(), want.len());
        }
    }

    /// An engine that panics takes nothing else with it: the session streams on, its scrollback
    /// keeps everything, the `sessions` lock is not poisoned, and the session is replayed from its
    /// raw scrollback from then on.
    #[test]
    fn a_panicking_engine_falls_back_to_raw_replays() {
        let m = SessionManager::new(1024);
        add_sessions(&m.sessions, [(1, vec![])]);
        m.sessions.lock().unwrap().get_mut(&1).unwrap().info.alive = true;
        let mut a = m.attach(1).unwrap();
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&m.sessions, &timers, 1, b"before\r\n", t0);
        m.sessions.lock().unwrap().get_mut(&1).unwrap().engine_fails = true;
        record_output_at(&m.sessions, &timers, 1, b"\x1b[?2004hduring\r\n", quiet(t0, 1));
        assert!(!m.sessions.is_poisoned(), "the panic poisoned the sessions lock");
        assert!(m.sessions.lock().unwrap()[&1].engine.is_none(), "the failed engine was kept");
        record_output_at(&m.sessions, &timers, 1, b"after", quiet(t0, 2));
        assert_eq!(drain(&mut a.events), vec![out(1, "before\r\n"), out(1, "\x1b[?2004hduring\r\n"), out(1, "after")]);
        m.sessions.lock().unwrap().get_mut(&1).unwrap().resize_engine(100, 30, quiet(t0, 3)); // no engine: nothing
        let a = m.attach(1).unwrap();
        assert_eq!((a.snapshot(), &a.screen), (&b"before\r\n\x1b[?2004hduring\r\nafter"[..], &None));
        // A client attaching gets the raw scrollback, with no size: as before the engine.
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        m.attach_bounded(1, &backlog).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ATTACHED_RAW_1.to_string(), "1:before\r\n\x1b[?2004hduring\r\nafter".into()]);
    }

    /// A snapshot that panics is contained too: that client gets the raw scrollback, and the
    /// session goes on without its engine.
    #[test]
    fn a_snapshot_that_panics_falls_back_to_the_raw_scrollback() {
        let (m, _input) = manager_with_input(1024);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&m.sessions, &timers, 1, b"text", Instant::now());
        m.sessions.lock().unwrap().get_mut(&1).unwrap().engine_fails = true;
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        m.attach_bounded(1, &backlog).unwrap();
        assert_eq!(backlog.write(usize::MAX), vec![ATTACHED_RAW_1.to_string(), "1:text".into()]);
        assert!(m.sessions.lock().unwrap()[&1].engine.is_none());
    }

    /// A resize reaches the engine after the output held so far, which the client's terminal
    /// parsed at the old size. Here the held output puts an `X` at column 15 of a 20-column row,
    /// then moves the cursor away: narrowed to 10, that row reflows into two, the `X` at column 5
    /// of the second (a wrapped row). Parsed after the resize, the cursor would stop at column 10,
    /// on the first row.
    #[test]
    fn resize_reaches_the_engine_after_held_output() {
        let sessions = live_session_without_process(1, []);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        sessions.lock().unwrap().get_mut(&1).unwrap().engine = Some(Engine::new(20, 5));
        record_output_at(&sessions, &timers, 1, b"a", t0);
        record_output_at(&sessions, &timers, 1, b"\x1b[1;15HX\x1b[4;1H", t0 + US); // held
        let mut map = sessions.lock().unwrap();
        let s = map.get_mut(&1).unwrap();
        assert_eq!(s.out.held.len(), FRAME_HEADER + 14, "the output was not held");
        s.resize_engine(10, 5, t0 + 2 * US);
        let grid = s.engine.as_ref().unwrap().term().grid();
        let at = (-(grid.history_size() as i32)..5)
            .flat_map(|y| (0..10).map(move |x| (y, x)))
            .find(|&(y, x)| grid[Line(y)][Column(x)].c == 'X')
            .expect("no X on the screen");
        assert_eq!(at.1, 4, "the X is not at column 5: the held output was parsed at the new size");
        assert!(grid[Line(at.0)].wrapped(), "the X's row does not continue the one above");
        assert_eq!(s.scrollback.snapshot(), b"a\x1b[1;15HX\x1b[4;1H", "the held output was not delivered");
    }

    // Queries answered from the engine: CPR, DSR 5, DECRQM.

    /// A step of a case in `fixtures/xterm-replies.json`.
    enum ReplyStep {
        Write(Vec<u8>),
        Resize(u16, u16),
    }

    /// The cases of `fixtures/xterm-replies.json` (apps/desktop/scripts/dump-replies.mjs): name,
    /// size, steps, and what xterm.js 6.0.0 answered.
    fn xterm_reply_cases() -> Vec<(String, u16, u16, Vec<ReplyStep>, String)> {
        let all: serde_json::Value = serde_json::from_str(include_str!("../fixtures/xterm-replies.json")).unwrap();
        let size = |v: &serde_json::Value| v.as_u64().unwrap() as u16;
        all.as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let steps = c["steps"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| match s.get("write") {
                        Some(w) => ReplyStep::Write(w.as_str().unwrap().as_bytes().to_vec()),
                        None => ReplyStep::Resize(size(&s["resize"][0]), size(&s["resize"][1])),
                    })
                    .collect();
                (c["name"].as_str().unwrap().to_string(), size(&c["cols"]), size(&c["rows"]), steps, c["replies"].as_str().unwrap().to_string())
            })
            .collect()
    }

    /// What the supervisor answers the program for `steps`, written to a session no client
    /// streams, in pieces of at most `piece` bytes, each delivered on its own.
    fn supervisor_replies(cols: u16, rows: u16, steps: &[ReplyStep], piece: usize) -> String {
        let (sessions, input) = session_with_input(1, []);
        sessions.lock().unwrap().get_mut(&1).unwrap().engine = Some(Engine::new(cols, rows));
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        let mut n = 0;
        for step in steps {
            match step {
                ReplyStep::Write(bytes) => {
                    for part in bytes.chunks(piece) {
                        n += 1;
                        record_output_at(&sessions, &timers, 1, part, quiet(t0, n));
                    }
                }
                ReplyStep::Resize(c, r) => {
                    n += 1;
                    sessions.lock().unwrap().get_mut(&1).unwrap().resize_engine(*c, *r, quiet(t0, n));
                }
            }
        }
        sent_to_program(&input)
    }

    /// Every query in the recorded cases is answered by the supervisor exactly as xterm.js
    /// answered it: CPR (pending wrap, origin mode, the alternate screen, after resizes), DSR 5,
    /// DECRQM for every mode set and reset, after RIS and DECSTR, the C1 forms, what a string
    /// hides, which parameter counts. Each case written whole, then a byte at a time (a query, a
    /// C1 control's two bytes, split anywhere, is answered once, where it completes).
    #[test]
    fn replies_match_xterm_js() {
        let cases = xterm_reply_cases();
        assert!(cases.len() > 50, "{} cases", cases.len());
        let (mut wrong, mut known) = (Vec::new(), Vec::new());
        for (name, cols, rows, steps, want) in &cases {
            for piece in [usize::MAX, 1] {
                let got = supervisor_replies(*cols, *rows, steps, piece);
                if got != *want {
                    let line = format!("{name} (pieces of {piece}): {got:?}, xterm.js {want:?}");
                    if REPLIES_KNOWN.iter().any(|&(case, whole, _)| case == name && (piece == 1 || whole)) {
                        known.push(line);
                    } else {
                        wrong.push(line);
                    }
                }
            }
        }
        for line in &known {
            println!("known (engine state, REPLIES_KNOWN): {line}");
        }
        assert!(wrong.is_empty(), "{} differ:\n{}", wrong.len(), wrong.join("\n"));
        // Self-checking: a known case that matches now is to be taken off the list.
        for &(case, whole, why) in REPLIES_KNOWN {
            let differs = |piece: usize| known.iter().any(|l| l.starts_with(&format!("{case} (pieces of {piece})")));
            assert!(
                differs(1) && differs(usize::MAX) == whole,
                "{case} ({why}) matches xterm.js now (whole: {}, a byte at a time: {}): update REPLIES_KNOWN",
                !differs(usize::MAX),
                !differs(1)
            );
        }
    }

    /// Cases whose replies differ because the engine's state differs from xterm.js's (the reply
    /// is read correctly from it): the case, whether whole writes differ too (else only a byte at
    /// a time), and why. For the engine to fix; each is printed while it differs.
    const REPLIES_KNOWN: &[(&str, bool, &str)] = &[];

    /// A session no client streams: each CPR is answered with the cursor where it was asked, not
    /// where the chunk ends.
    #[test]
    fn a_detached_sessions_cpr_is_answered_with_the_cursor_at_that_point() {
        let (sessions, input) = session_with_input(1, []);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&sessions, &timers, 1, b"abc\x1b[6ndef\x1b[6n\r\n\x1b[?6n", Instant::now());
        assert_eq!(sent_to_program(&input), "\x1b[1;4R\x1b[1;7R\x1b[?2;1R");
    }

    #[test]
    fn a_cpr_in_output_a_live_client_receives_is_left_to_it() {
        let (sub, mut rx) = subscriber(1);
        let (sessions, input) = session_with_input(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        record_output_at(&sessions, &timers, 1, b"ab\x1b[6n\x1b[5n\x1b[?2004$p", Instant::now());
        assert_eq!(sent_to_program(&input), "", "a query a client received was answered twice");
        assert_eq!(drain(&mut rx), vec![out(1, "ab\x1b[6n\x1b[5n\x1b[?2004$p")]);
        // The engine was still fed: answered from it once no client streams.
        let sessions2 = Arc::clone(&sessions);
        sessions2.lock().unwrap().get_mut(&1).unwrap().subscribers.clear();
        record_output_at(&sessions, &timers, 1, b"\x1b[6n", quiet(Instant::now(), 1));
        assert_eq!(sent_to_program(&input), "\x1b[1;3R");
    }

    /// Split between reads anywhere (here inside the parameters, and between ESC and `[`), a CPR
    /// is answered once, with the cursor as of the byte that completes it. (A C1 CSI split between
    /// its two bytes: `replies_match_xterm_js`, a byte at a time.)
    #[test]
    fn a_cpr_split_across_chunks_is_answered_once() {
        let (sessions, input) = session_with_input(1, []);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        for (i, part) in [&b"xy\x1b["[..], b"6", b"nz\x1b", b"[6", b"n"].into_iter().enumerate() {
            record_output_at(&sessions, &timers, 1, part, quiet(t0, i as u32));
        }
        assert_eq!(sent_to_program(&input), "\x1b[1;3R\x1b[1;4R");
    }

    /// ConPTY's win32-input-mode (`?9001`), which the engine does not keep, is set on it for the
    /// snapshot, also from a C1 CSI.
    #[test]
    fn win32_input_mode_is_tracked_for_the_snapshot() {
        let sessions = live_session_without_process(1, []);
        let timers = Arc::new(Timers::new(true));
        let t0 = Instant::now();
        record_output_at(&sessions, &timers, 1, b"\x1b[?1004h\x1b[?9001h$ ", t0);
        let snap = String::from_utf8(session_snapshot(&sessions, 1)).unwrap();
        assert!(snap.contains("\x1b[?9001h"), "{snap:?}");
        record_output_at(&sessions, &timers, 1, "\u{9b}?9001l".as_bytes(), quiet(t0, 1));
        let snap = String::from_utf8(session_snapshot(&sessions, 1)).unwrap();
        assert!(!snap.contains("9001"), "{snap:?}");
    }

    /// The documented limitation is gone: a hidden tab that is held (its session floods) gets its
    /// CPR and DECRQM answered from the session's state, by the supervisor, once each, with the
    /// cursor of their own point in the stream, on every side of the hold: written before it (the
    /// client), queued at it (the supervisor, when it is dropped), in the chunk that brings it,
    /// while held, and in the chunk that brings the tab back (the client).
    #[test]
    fn a_held_hidden_tab_gets_its_cpr_answered_from_the_engine_once() {
        let (m, input) = manager_with_policy(1 << 22, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let mut term = Term::default();
        term.take(backlog.write(usize::MAX));
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        // 40 KiB of text on one row of 80 columns each time: the cursor's column moves on.
        let big = |q: &str| format!("\r{}{q}", "f".repeat(40 << 10));
        record_output_at(&m.sessions, &timers, 1, big("\x1b[6n").as_bytes(), t0 + MS); // written
        term.take(backlog.write(usize::MAX));
        record_output_at(&m.sessions, &timers, 1, b"\r\nab\x1b[6n", t0 + 2 * MS); // unwritten at the hold
        record_output_at(&m.sessions, &timers, 1, format!("{}\x1b[6n", "g".repeat((40 << 10) + 5)).as_bytes(), t0 + 3 * MS); // brings the hold
        assert!(held_at(&hidden).is_some());
        // After `ab`, 40 965 more cells at 80 columns: 512 rows and 7, so the cursor is at column 8.
        assert_eq!(sent_to_program(&input), "\x1b[24;3R\x1b[24;8R", "not answered once each, in order, from the engine");
        record_output_at(&m.sessions, &timers, 1, b"held\x1b[6n\x1b[?2004h\x1b[?2004$p", t0 + 4 * MS);
        assert_eq!(sent_to_program(&input), "\x1b[24;12R\x1b[?2004;1$y");
        record_output_at(&m.sessions, &timers, 1, b"back\x1b[6n", t0 + 3 * MS + HIDDEN_HOLD_OFF);
        assert_eq!(held_at(&hidden), None);
        assert_eq!(sent_to_program(&input), "", "the supervisor answered what the client is sent live");
        term.take(backlog.write(usize::MAX));
        assert_eq!(term.live.matches("\x1b[6n").count(), 2, "the client is not sent the first and last live");
    }

    // Output frames end on whole characters.

    #[test]
    fn partial_utf8_tails_are_found_and_nothing_else() {
        assert_eq!(partial_utf8_tail(b""), 0);
        assert_eq!(partial_utf8_tail(b"abc"), 0);
        assert_eq!(partial_utf8_tail("a…".as_bytes()), 0);
        assert_eq!(partial_utf8_tail(b"a\xe2"), 1);
        assert_eq!(partial_utf8_tail(b"a\xe2\x80"), 2);
        assert_eq!(partial_utf8_tail(b"\xf0\x9f\x98"), 3);
        assert_eq!(partial_utf8_tail("😀".as_bytes()), 0);
        assert_eq!(partial_utf8_tail(b"\xc2"), 1, "a C1 control's lead byte");
        // Not UTF-8 (stray continuations, bytes no sequence starts with): left as they are.
        assert_eq!(partial_utf8_tail(b"a\x80\x80\x80"), 0);
        assert_eq!(partial_utf8_tail(b"a\xc0"), 0);
        assert_eq!(partial_utf8_tail(b"a\xff"), 0);
        assert_eq!(partial_utf8_tail(b"\xe2\x80\x8d\x80"), 0);
    }

    /// Reads that end inside characters (`E2 80 | 8D`, the ZWJ; `…` split each way; a 4-byte
    /// emoji; a C1 CSI) are delivered as chunks that each hold whole characters only, merged or
    /// alone, with every byte once, in order, and stream offsets that count exactly the bytes
    /// delivered. A character the program never finished goes out as it is, before `Exited`.
    #[test]
    fn no_delivered_chunk_ends_inside_a_character() {
        let (sub, mut rx) = subscriber(1);
        let sessions = live_session_without_process(1, [sub]);
        let timers = Arc::new(Timers::new(true));
        let reads: [&[u8]; 9] = [b"a\xe2\x80", b"\x8d|", b"\xe2", b"\x80\xa6|\xe2\x80", b"\xa6", b"\xf0\x9f", b"\x98\x80 \xc2", b"\x9b6n", b"end\xc3"];
        let t0 = Instant::now();
        for (i, r) in reads.iter().enumerate() {
            // Alternately alone and back to back (merged by the coalescer).
            let at = if i % 2 == 0 { quiet(t0, i as u32) } else { quiet(t0, i as u32 - 1) + US };
            fire_due(&sessions, &timers, at);
            record_output_at(&sessions, &timers, 1, r, at);
        }
        fire_due(&sessions, &timers, quiet(t0, 20));
        record_exit(&sessions, 1, Some(0));
        let events = drain(&mut rx);
        let mut all = Vec::new();
        let mut end = 0;
        for ev in &events {
            if let Event::Output(_, c) = ev {
                if ev != events.iter().rev().find(|e| matches!(e, Event::Output(..))).unwrap() {
                    assert!(std::str::from_utf8(c).is_ok(), "a chunk splits a character: {c:?}");
                }
                end += c.len() as u64;
                assert_eq!(c.end(), end, "a chunk's stream offset is not the bytes delivered");
                all.extend_from_slice(c);
            }
        }
        assert_eq!(all, reads.concat(), "bytes were lost, repeated or reordered");
        assert!(events.iter().filter(|e| matches!(e, Event::Output(..))).count() >= 4);
        assert!(all.ends_with(b"end\xc3") && events.last() == Some(&Event::Exited(1, Some(0), false)), "the unfinished character was not sent before the exit");
        assert_eq!(sessions.lock().unwrap()[&1].scrollback.snapshot(), reads.concat());
    }

    /// The same through what a client is sent (the backlog's frames, merged as the writer merges
    /// them): live frames, a held tab's catch-up and its snapshot all hold whole characters only,
    /// when every read ends inside one. Decoded as xterm.js decodes each write on its own, no
    /// character is lost: the client's terminal holds the stream's text.
    #[test]
    fn no_frame_a_client_is_sent_ends_inside_a_character() {
        let (m, _input) = manager_with_policy(1 << 22, LIGHT);
        let timers = Arc::new(Timers::new(true));
        let backlog = Arc::new(Backlog::new(1 << 26, 1));
        let lane = m.attach_bounded(1, &backlog).unwrap();
        let mut frames = backlog.write(usize::MAX);
        let t0 = Instant::now();
        let hidden = m.pause_at(1, &backlog, Some(&lane), t0).unwrap().unwrap();
        // Reads of 1 000 bytes of `…’` lines: nearly every one ends inside a character.
        let text: String = (0..5_000).map(|n| format!("{}’{n}\r\n", "…".repeat(30))).collect();
        let mut at = t0;
        for (i, read) in text.as_bytes().chunks(1_000).enumerate() {
            at += if i % 3 == 0 { 2 * MS } else { 100 * US };
            fire_due(&m.sessions, &timers, at);
            record_output_at(&m.sessions, &timers, 1, read, at);
            if i % 7 == 0 {
                frames.extend(backlog.write(usize::MAX)); // a client that reads now and then
            }
        }
        assert!(held_at(&hidden).is_some(), "the flood was not held");
        // Light again: the held tab comes back by itself (a snapshot: it missed more than
        // CATCH_UP_MAX), then streams.
        let back = at + HIDDEN_HOLD_OFF + MS;
        record_output_at(&m.sessions, &timers, 1, "tail …".as_bytes(), back);
        m.resume(1, &backlog, &hidden).unwrap();
        frames.extend(backlog.write(usize::MAX));
        let outputs: Vec<&str> = frames.iter().filter_map(|f| f.strip_prefix("1:")).collect();
        assert!(outputs.len() > 10, "{} frames", outputs.len());
        // `Backlog::write` decodes each frame lossily: a split character would show as U+FFFD.
        let broken = outputs.iter().filter(|f| f.contains('\u{fffd}')).count();
        assert_eq!(broken, 0, "{broken} of {} frames split a character", outputs.len());
        let mut term = Term::default();
        term.take(frames);
        assert!(term.replays == 2, "the attach and the comeback: {} snapshots", term.replays);
        assert_eq!(snap(term.bytes.as_bytes()), snap(format!("{text}tail …").as_bytes()));
    }

    // ---------------------------------------------------------------------------------------------
    // Signals (plan Task 13).

    /// A live session `id` (no process) whose signals go to a channel, settled by manual timers.
    fn signalling(id: SessionId, cols: u16, rows: u16) -> (Sessions, Arc<SignalTimers>, UnboundedReceiver<kaava_ipc::ServerMsg>) {
        let sessions: Sessions = Arc::default();
        let timers = Arc::new(SignalTimers::new(&sessions, true));
        let watchers = Arc::new(Watchers::default());
        let (tx, rx) = unbounded_channel();
        watchers.add(Watcher::Channel(tx));
        let mut s = Session::new(info(id), cols, rows, 1 << 20);
        s.pty = Pty::Released;
        s.watchers = Some(watchers);
        s.signal_timers = Some(Arc::clone(&timers));
        sessions.lock().unwrap().insert(id, s);
        (sessions, timers, rx)
    }

    /// The earliest signals check armed, if any.
    fn next_check(timers: &SignalTimers) -> Option<Instant> {
        timers.state.lock().unwrap().due.peek().map(|Reverse((at, _))| *at)
    }

    /// Fires every signals check due by `until`, each at its own time, as the timer thread would;
    /// `on` gets the messages each one sent.
    /// A check that arms itself again at the time it fired would spin the timer thread: that fails
    /// here at once rather than hanging the test.
    fn fire_signals_until(sessions: &Sessions, timers: &SignalTimers, until: Instant, mut on: impl FnMut(Instant)) {
        let mut last = (None, 0);
        while let Some(at) = next_check(timers).filter(|&at| at <= until) {
            last = if last.0 == Some(at) { (Some(at), last.1 + 1) } else { (Some(at), 0) };
            assert!(last.1 < 100, "a signals check armed again for the time it fired at: the timer would spin");
            let ids: Vec<SessionId> = {
                let mut st = timers.state.lock().unwrap();
                std::iter::from_fn(|| match st.due.peek() {
                    Some(Reverse((t, _))) if *t <= at => st.due.pop().map(|Reverse((_, id))| id),
                    _ => None,
                })
                .collect()
            };
            fire_signals(sessions, &ids, at);
            on(at);
        }
    }

    fn deliver_at(sessions: &Sessions, id: SessionId, bytes: &[u8], now: Instant) {
        let mut map = sessions.lock().unwrap();
        map.get_mut(&id).unwrap().deliver(Chunk::new(id, bytes), now);
    }

    fn signal_msgs(rx: &mut UnboundedReceiver<kaava_ipc::ServerMsg>) -> Vec<kaava_ipc::ServerMsg> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    fn title_of(m: &kaava_ipc::ServerMsg) -> Option<&str> {
        match m {
            kaava_ipc::ServerMsg::Signals { title, .. } => title.as_deref(),
            other => panic!("not signals: {other:?}"),
        }
    }

    #[test]
    fn a_hundred_titles_in_100_ms_make_one_message_with_the_last_and_a_quiet_session_sends_nothing_more() {
        let (sessions, timers, mut rx) = signalling(1, 80, 24);
        let t0 = Instant::now();
        let mut sent: Vec<(Instant, kaava_ipc::ServerMsg)> = Vec::new();
        for i in 0..100u32 {
            let at = t0 + i * MS;
            fire_signals_until(&sessions, &timers, at, |_| {});
            sent.extend(signal_msgs(&mut rx).into_iter().map(|m| (at, m)));
            deliver_at(&sessions, 1, format!("\x1b]0;title {i}\x07").as_bytes(), at);
            sent.extend(signal_msgs(&mut rx).into_iter().map(|m| (at, m)));
        }
        fire_signals_until(&sessions, &timers, t0 + Duration::from_secs(10), |at| sent.extend(signal_msgs(&mut rx).into_iter().map(|m| (at, m))));
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].0, t0 + 99 * MS + crate::signals::HOLD, "300 ms after the last change");
        assert_eq!(
            sent[0].1,
            kaava_ipc::ServerMsg::Signals { session_id: 1, title: Some("title 99".into()), cursor_hidden: false, progress: None, agent: None, bell: false }
        );
        assert_eq!(next_check(&timers), None, "quiet: no timer armed");
        deliver_at(&sessions, 1, b"plain output, no sequence\r\n", t0 + Duration::from_secs(11));
        assert_eq!(next_check(&timers), None);
        assert!(signal_msgs(&mut rx).is_empty());
    }

    #[test]
    fn changes_that_each_settle_are_sent_at_most_four_a_second() {
        let (sessions, timers, mut rx) = signalling(1, 80, 24);
        let t0 = Instant::now();
        let mut times = Vec::new();
        let mut titles = Vec::new();
        for i in 0..20u32 {
            let at = t0 + i * 310 * MS;
            fire_signals_until(&sessions, &timers, at, |at| {
                for m in signal_msgs(&mut rx) {
                    times.push(at);
                    titles.push(title_of(&m).unwrap().to_owned());
                }
            });
            deliver_at(&sessions, 1, format!("\x1b]2;{i}\x07").as_bytes(), at);
        }
        fire_signals_until(&sessions, &timers, t0 + Duration::from_secs(60), |at| {
            for m in signal_msgs(&mut rx) {
                times.push(at);
                titles.push(title_of(&m).unwrap().to_owned());
            }
        });
        assert_eq!(titles, (0..20).map(|i| i.to_string()).collect::<Vec<_>>());
        assert!(times.windows(2).all(|w| w[1] - w[0] >= crate::signals::MIN_GAP), "{times:?}");
    }

    #[test]
    fn a_bell_in_plain_text_is_seen_and_the_cursor_settles_over_chunks() {
        let (sessions, timers, mut rx) = signalling(1, 80, 24);
        let t0 = Instant::now();
        // No ESC at all: the fast path that skips scanning must still see the BEL.
        deliver_at(&sessions, 1, b"done\x07\r\n", t0);
        assert_eq!(
            signal_msgs(&mut rx),
            vec![kaava_ipc::ServerMsg::Signals { session_id: 1, title: None, cursor_hidden: false, progress: None, agent: None, bell: true }],
            "a bell goes at once"
        );
        // A sequence split over two chunks counts once it is whole.
        deliver_at(&sessions, 1, b"\x1b[?2", t0 + 1000 * MS);
        deliver_at(&sessions, 1, b"5l", t0 + 1001 * MS);
        fire_signals_until(&sessions, &timers, t0 + 1300 * MS, |_| {});
        assert!(signal_msgs(&mut rx).is_empty(), "not yet held 300 ms");
        fire_signals_until(&sessions, &timers, t0 + 1301 * MS, |_| {});
        assert_eq!(
            signal_msgs(&mut rx),
            vec![kaava_ipc::ServerMsg::Signals { session_id: 1, title: None, cursor_hidden: true, progress: None, agent: None, bell: false }]
        );
    }

    #[test]
    fn an_ended_session_sends_no_more_signals() {
        let (sessions, timers, mut rx) = signalling(1, 80, 24);
        let t0 = Instant::now();
        deliver_at(&sessions, 1, b"\x1b]0;last\x07", t0);
        sessions.lock().unwrap().get_mut(&1).unwrap().info.alive = false;
        fire_signals_until(&sessions, &timers, t0 + Duration::from_secs(5), |_| {});
        assert!(signal_msgs(&mut rx).is_empty());
    }

    #[test]
    fn a_new_watcher_is_told_what_the_others_were_then_every_message() {
        let manager = SessionManager::new(1 << 20);
        let t0 = Instant::now();
        {
            let mut map = manager.sessions.lock().unwrap();
            for id in [2, 1, 3] {
                let mut s = Session::new(info(id), 80, 24, 1 << 20);
                s.pty = Pty::Released;
                s.watchers = Some(Arc::clone(&manager.watchers));
                map.insert(id, s);
            }
            // Session 1 told its watchers a title (none were watching), 2 only changed it (not
            // settled yet), 3 said nothing.
            let s = map.get_mut(&1).unwrap();
            s.deliver(Chunk::new(1, b"\x1b]0;one\x07\x1b[?25l"), t0);
            s.pump_signals(t0 + 300 * MS);
            map.get_mut(&2).unwrap().deliver(Chunk::new(2, b"\x1b]0;two\x07"), t0 + 200 * MS);
        }
        let mut first = manager.watch_signals_channel();
        assert_eq!(
            signal_msgs(&mut first),
            vec![kaava_ipc::ServerMsg::Signals { session_id: 1, title: Some("one".into()), cursor_hidden: true, progress: None, agent: None, bell: false }]
        );
        let mut second = manager.watch_signals_channel();
        assert_eq!(signal_msgs(&mut second).len(), 1);
        manager.sessions.lock().unwrap().get_mut(&2).unwrap().pump_signals(t0 + 500 * MS);
        let two = kaava_ipc::ServerMsg::Signals { session_id: 2, title: Some("two".into()), cursor_hidden: false, progress: None, agent: None, bell: false };
        assert_eq!(signal_msgs(&mut first), vec![two.clone()]);
        assert_eq!(signal_msgs(&mut second), vec![two]);
        // A watcher that has gone is dropped; the others still get theirs.
        drop(first);
        let mut map = manager.sessions.lock().unwrap();
        map.get_mut(&3).unwrap().deliver(Chunk::new(3, b"\x07"), t0 + 600 * MS);
        drop(map);
        assert_eq!(signal_msgs(&mut second).len(), 1);
        assert_eq!(manager.watchers.list.lock().unwrap().len(), 1);
    }

    // ---------------------------------------------------------------------------------------------
    // The recordings of Task 3 (tests/fixtures/claude-signals), replayed through the session's
    // delivery path (the scanner, the engine, the settler) at the times they were recorded.

    /// The signals messages a recording makes, each with the time it was sent (ms from launch):
    /// the settled stream, and what a client that shows the session and one that does not are
    /// told of it.
    struct Replay {
        messages: Vec<(u64, kaava_ipc::ServerMsg)>,
        shown: Vec<(u64, kaava_ipc::ServerMsg)>,
        hidden: Vec<(u64, kaava_ipc::ServerMsg)>,
    }

    fn fixture_dir() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-signals")
    }

    fn replay(name: &str) -> Replay {
        use alacritty_terminal::term::TermMode;
        let dir = fixture_dir();
        let bytes = std::fs::read(dir.join(format!("{name}.bin"))).unwrap();
        let times = std::fs::read_to_string(dir.join(format!("{name}.times.tsv"))).unwrap();
        // The recordings were made at 120 x 30 (their README).
        let (sessions, timers, mut rx) = signalling(1, 120, 30);
        let (mut shown_rx, _) = client(&sessions, 1, Some(1));
        let (mut hidden_rx, _) = client(&sessions, 1, Some(2));
        let t0 = Instant::now();
        let ms = |at: Instant| (at - t0).as_millis() as u64;
        let (mut messages, mut shown, mut hidden) = (Vec::new(), Vec::new(), Vec::new());
        let mut take = |at: Instant| {
            messages.extend(signal_msgs(&mut rx).into_iter().map(|m| (ms(at), m)));
            shown.extend(signal_msgs(&mut shown_rx).into_iter().map(|m| (ms(at), m)));
            hidden.extend(signal_msgs(&mut hidden_rx).into_iter().map(|m| (ms(at), m)));
        };
        let mut last = t0;
        for line in times.lines().filter(|l| !l.trim().is_empty()) {
            let f: Vec<u64> = line.split('\t').map(|x| x.trim().parse().unwrap()).collect();
            let (at, offset, len) = (t0 + Duration::from_millis(f[0]), f[1] as usize, f[2] as usize);
            fire_signals_until(&sessions, &timers, at, &mut take);
            deliver_at(&sessions, 1, &bytes[offset..offset + len], at);
            take(at);
            last = at;
            // The scanner reads the title and the cursor as the session's engine (xterm.js's
            // semantics) holds them, at every chunk's end.
            let mut map = sessions.lock().unwrap();
            let s = map.get_mut(&1).unwrap();
            let engine = s.engine.as_mut().unwrap();
            engine.settle();
            let (title, shown) = (engine.term().title().map(str::to_owned), engine.mode().contains(TermMode::SHOW_CURSOR));
            let sig = s.vt.signals();
            assert_eq!((sig.title.clone(), !sig.cursor_hidden), (title, shown), "{name} at {} ms", f[0]);
        }
        fire_signals_until(&sessions, &timers, last + Duration::from_secs(10), &mut take);
        Replay { messages, shown, hidden }
    }

    /// A client watching the signals of `sessions` (the watchers of session `id`), showing
    /// `shows`; it is told what a connection is told ([`Watcher::Client`]).
    fn client(sessions: &Sessions, id: SessionId, shows: Option<SessionId>) -> (UnboundedReceiver<kaava_ipc::ServerMsg>, Arc<Mutex<Option<SessionId>>>) {
        let watchers = Arc::clone(sessions.lock().unwrap()[&id].watchers.as_ref().unwrap());
        let (tx, rx) = unbounded_channel();
        let focus = Arc::new(Mutex::new(shows));
        watchers.add(Watcher::Client(tx, Arc::clone(&focus), Teller::default()));
        (rx, focus)
    }

    fn facts_of(m: &kaava_ipc::ServerMsg) -> Facts {
        match m {
            kaava_ipc::ServerMsg::Signals { title, cursor_hidden, progress, agent, .. } => {
                Facts { title: title.clone(), cursor_hidden: *cursor_hidden, progress: progress.map(|p| (p.state, p.value)), agent: agent.clone() }
            }
            other => panic!("not signals: {other:?}"),
        }
    }

    fn rang(m: &kaava_ipc::ServerMsg) -> bool {
        matches!(m, kaava_ipc::ServerMsg::Signals { bell: true, .. })
    }

    /// The facts of the latest message of `stream` at `t` ms, if any.
    fn facts_at(stream: &[(u64, kaava_ipc::ServerMsg)], t: u64) -> Option<Facts> {
        stream.iter().rev().find(|(ms, _)| *ms <= t).map(|(_, m)| facts_of(m))
    }

    #[test]
    fn a_spinner_turn_goes_only_to_the_client_that_shows_the_session_at_most_once_a_second() {
        let (sessions, timers, tap) = signalling(1, 80, 24);
        let (shows, _) = client(&sessions, 1, Some(1));
        let (other, _) = client(&sessions, 1, Some(2));
        let t0 = Instant::now();
        let ms = |at: Instant| (at - t0).as_millis() as u64;
        // What the settler sent, and what each client was told.
        let mut rx = [tap, shows, other];
        let mut got: [Vec<(u64, kaava_ipc::ServerMsg)>; 3] = Default::default();
        let mut take = |at: Instant| {
            for (rx, got) in rx.iter_mut().zip(got.iter_mut()) {
                got.extend(signal_msgs(rx).into_iter().map(|m| (ms(at), m)));
            }
        };
        // Claude Code's spinner: the glyph turns every 960 ms, 10 times.
        for i in 0..11u32 {
            let at = t0 + i * 960 * MS;
            fire_signals_until(&sessions, &timers, at, &mut take);
            let glyph = if i % 2 == 0 { '◐' } else { '◑' };
            deliver_at(&sessions, 1, format!("\x1b]0;{glyph} Working on it\x07").as_bytes(), at);
            take(at);
        }
        let end = t0 + 10 * 960 * MS + 2000 * MS;
        fire_signals_until(&sessions, &timers, end, &mut take);
        // The turn ends right after a turn held back: both clients are told as it settles.
        let at = end + 100 * MS;
        deliver_at(&sessions, 1, "\x1b]0;◑ Working on it\x07".as_bytes(), at);
        take(at);
        fire_signals_until(&sessions, &timers, at + 400 * MS, &mut take);
        deliver_at(&sessions, 1, "\x1b]0;✳ Working on it\x07".as_bytes(), at + 400 * MS);
        take(at + 400 * MS);
        fire_signals_until(&sessions, &timers, at + 5000 * MS, &mut take);
        let [settled, got_shows, got_other] = got;
        let before = |s: &[(u64, kaava_ipc::ServerMsg)]| s.iter().filter(|(t, _)| *t <= ms(end)).cloned().collect::<Vec<_>>();
        let (settled_turns, shows_turns) = (before(&settled), before(&got_shows));
        assert_eq!(settled_turns.len(), 11, "the settler sends every turn: {settled:?}");
        // The client that does not show it: the first title, no turn, then the end of the turn.
        let titles = |s: &[(u64, kaava_ipc::ServerMsg)]| s.iter().map(|(t, m)| (*t, title_of(m).unwrap().to_owned())).collect::<Vec<_>>();
        let done_at = ms(at + 700 * MS);
        assert_eq!(titles(&got_other), vec![(300, "◐ Working on it".to_owned()), (done_at, "✳ Working on it".to_owned())]);
        // The one that shows it: never two within a second, and the title on screen is never more
        // than a second behind the settled one.
        assert!(shows_turns.windows(2).all(|w| w[1].0 - w[0].0 >= 1000), "{shows_turns:?}");
        assert!(shows_turns.len() >= 9, "{} of 11 turns", shows_turns.len());
        for t in (300..=ms(end)).step_by(10) {
            let behind = (t.saturating_sub(1000)..=t).step_by(10).any(|u| facts_at(&settled, u) == facts_at(&got_shows, t));
            assert!(behind, "at {t} ms the shown title is {:?}, more than 1 s behind {:?}", facts_at(&got_shows, t), facts_at(&settled, t));
        }
        assert_eq!(facts_at(&got_shows, ms(end)), facts_at(&settled, ms(end)), "the last turn is told");
        // The end of the turn: as the settler sends it, to both.
        let done = |s: &[(u64, kaava_ipc::ServerMsg)]| s.iter().find(|(_, m)| title_of(m) == Some("✳ Working on it")).map(|(ms, _)| *ms);
        assert_eq!(done(&settled), Some(done_at), "the settler: 300 ms after it");
        assert_eq!(done(&got_shows), Some(done_at), "at once");
    }

    #[test]
    fn a_client_that_comes_to_show_a_session_is_told_its_held_turn_at_once() {
        let manager = SessionManager::new(1 << 20);
        let timers = Arc::new(SignalTimers::new(&manager.sessions, true));
        {
            let mut map = manager.sessions.lock().unwrap();
            for id in [1, 2] {
                let mut s = Session::new(info(id), 80, 24, 1 << 20);
                s.pty = Pty::Released;
                s.watchers = Some(Arc::clone(&manager.watchers));
                s.signal_timers = Some(Arc::clone(&timers));
                map.insert(id, s);
            }
        }
        let (mut rx, focus) = manager.watch_signals_client();
        *focus.lock().unwrap() = Some(2);
        // Session 1 turned its glyph 3 s ago, while the client showed session 2.
        let t0 = Instant::now() - Duration::from_secs(5);
        deliver_at(&manager.sessions, 1, "\x1b]0;◐ one\x07".as_bytes(), t0);
        fire_signals_until(&manager.sessions, &timers, t0 + 1000 * MS, |_| {});
        deliver_at(&manager.sessions, 1, "\x1b]0;◑ one\x07".as_bytes(), t0 + 2000 * MS);
        fire_signals_until(&manager.sessions, &timers, t0 + 3000 * MS, |_| {});
        assert_eq!(signal_msgs(&mut rx).iter().map(|m| title_of(m).unwrap()).collect::<Vec<_>>(), ["◐ one"], "held back");
        assert_eq!(next_check(&timers), None, "nothing is armed for a session not shown");
        manager.signals_shown(2);
        assert!(signal_msgs(&mut rx).is_empty(), "session 2 has nothing held");
        *focus.lock().unwrap() = Some(1);
        manager.signals_shown(1);
        assert_eq!(signal_msgs(&mut rx).iter().map(|m| title_of(m).unwrap()).collect::<Vec<_>>(), ["◑ one"], "told at once");
        // A new watcher is told the latest as it starts, and a turn of that counts as a turn.
        let (mut late, late_focus) = manager.watch_signals_client();
        assert_eq!(signal_msgs(&mut late).iter().map(|m| title_of(m).unwrap()).collect::<Vec<_>>(), ["◑ one"]);
        *late_focus.lock().unwrap() = Some(2);
        let now = Instant::now();
        deliver_at(&manager.sessions, 1, "\x1b]0;◐ one\x07".as_bytes(), now);
        fire_signals_until(&manager.sessions, &timers, now + 1000 * MS, |_| {});
        assert!(signal_msgs(&mut late).is_empty(), "a turn, not shown");
    }

    #[test]
    fn the_recordings_tell_a_client_every_change_of_state_and_spinner_turns_only_where_shown() {
        for name in ["kaava-env-turns", "wt-env-long-turn", "kaava-env-focus"] {
            let r = replay(name);
            let turn_at = |i: usize| i > 0 && !rang(&r.messages[i].1) && spinner_only(&facts_of(&r.messages[i - 1].1), &facts_of(&r.messages[i].1));
            let turns = (0..r.messages.len()).filter(|&i| turn_at(i)).count();
            // The client that does not show the session: every settled message but the turns, at
            // the time it settled; no turn at all.
            for (i, (ms, m)) in r.messages.iter().enumerate() {
                let told = r.hidden.iter().any(|(t, h)| t == ms && h == m);
                assert!(turn_at(i) || told, "{name}: the change at {ms} ms ({m:?}) was not told at once");
            }
            assert!(r.hidden.iter().all(|h| r.messages.contains(h)), "{name}: told something not settled");
            assert!(r.hidden.windows(2).all(|w| rang(&w[1].1) || !spinner_only(&facts_of(&w[0].1), &facts_of(&w[1].1))), "{name}: a turn told");
            assert_eq!(r.hidden.len(), r.messages.len() - turns, "{name}");
            // The client that shows it: turns at most once a second, never more than a second
            // behind, and the same last word.
            let mut gaps = r.shown.windows(2).filter(|w| spinner_only(&facts_of(&w[0].1), &facts_of(&w[1].1)) && !rang(&w[1].1));
            assert!(gaps.all(|w| w[1].0 - w[0].0 >= 1000), "{name}: two turns within a second");
            let end = r.messages.last().map_or(0, |(ms, _)| *ms) + 2000;
            for t in (0..=end).step_by(50) {
                let ok = (t.saturating_sub(1000)..=t).step_by(10).any(|u| facts_at(&r.messages, u) == facts_at(&r.shown, t));
                assert!(ok, "{name}: at {t} ms the shown client is more than 1 s behind");
            }
            assert_eq!(facts_at(&r.shown, end), facts_at(&r.messages, end), "{name}");
        }
        // The long turn is mostly turns: a client that does not show it is told under half.
        let r = replay("wt-env-long-turn");
        assert!(r.hidden.len() * 2 < r.messages.len(), "{} of {} told", r.hidden.len(), r.messages.len());
    }

    /// The stream as committed for the frontend's replay test (`apps/desktop/src/state/signals.replay.test.ts`):
    /// one message a line.
    fn stream_json(r: &Replay) -> String {
        let lines: Vec<String> = r
            .messages
            .iter()
            .map(|(ms, m)| {
                let mut v = serde_json::to_value(m).unwrap();
                v.as_object_mut().unwrap().insert("ms".into(), (*ms).into());
                format!("  {}", serde_json::to_string(&v).unwrap())
            })
            .collect();
        format!("[\n{}\n]\n", lines.join(",\n"))
    }

    /// The hand labels: `from-s to-s state`.
    fn labels(name: &str) -> Vec<(f64, f64, String)> {
        std::fs::read_to_string(fixture_dir().join(format!("{name}.labels.tsv")))
            .unwrap()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                (f[0].parse().unwrap(), f[1].parse().unwrap(), f[2].to_owned())
            })
            .collect()
    }

    #[test]
    fn the_recordings_replay_to_the_committed_signals_streams() {
        for name in ["kaava-env-turns", "wt-env-long-turn", "kaava-env-focus"] {
            let got = stream_json(&replay(name));
            let path = fixture_dir().join(format!("{name}.signals.json"));
            if std::env::var_os("KAAVA_BLESS").is_some() {
                std::fs::write(&path, &got).unwrap();
            }
            let want = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
            assert!(got == want, "{name}: the stream differs from {} (KAAVA_BLESS=1 rewrites it):\n{got}", path.display());
        }
    }

    #[test]
    fn the_settled_signals_agree_with_the_hand_labels_and_say_nothing_false() {
        // The research's rule on what the supervisor sends: working while the title starts with a
        // spinner glyph (anything but ✳), else waiting while the cursor is hidden, else idle;
        // sampled every 100 ms, 0.5 s left out around each labelled change (as the research
        // scored it, plus the 300 ms hold and the 250 ms gap).
        let phase = |m: &kaava_ipc::ServerMsg| match m {
            kaava_ipc::ServerMsg::Signals { title, cursor_hidden, .. } => {
                let spinner = title.as_deref().is_some_and(|t| t.chars().next().is_some_and(|c| !c.is_alphanumeric() && !c.is_whitespace() && c != '✳') && t.chars().nth(1) == Some(' '));
                if spinner {
                    "working"
                } else if *cursor_hidden {
                    "waiting"
                } else {
                    "idle"
                }
            }
            _ => unreachable!(),
        };
        for name in ["kaava-env-turns", "wt-env-long-turn"] {
            let r = replay(name);
            let (mut scored, mut wrong) = (0, Vec::new());
            for (from, to, want) in labels(name) {
                let mut t = ((from + 0.5) * 1000.0) as u64;
                while t + 500 <= (to * 1000.0) as u64 {
                    let state = r.messages.iter().rev().find(|(ms, _)| *ms <= t).map_or("idle", |(_, m)| phase(m));
                    scored += 1;
                    if state != want {
                        wrong.push(format!("{t} ms: {state}, labelled {want}"));
                    }
                    t += 100;
                }
            }
            assert!(scored > 1000, "{name}: {scored} samples");
            assert_eq!(wrong, Vec::<String>::new(), "{name}");
            assert!(r.messages.windows(2).all(|w| w[1].0 - w[0].0 >= 250), "{name}: two messages within 250 ms");
            // What a client is told of a session it does not show (no spinner turns) agrees with
            // the labels at every sample too: no state is lost with the turns.
            let mut wrong = Vec::new();
            for (from, to, want) in labels(name) {
                let mut t = ((from + 0.5) * 1000.0) as u64;
                while t + 500 <= (to * 1000.0) as u64 {
                    let state = r.hidden.iter().rev().find(|(ms, _)| *ms <= t).map_or("idle", |(_, m)| phase(m));
                    if state != want {
                        wrong.push(format!("{t} ms: {state}, labelled {want}"));
                    }
                    t += 100;
                }
            }
            assert_eq!(wrong, Vec::<String>::new(), "{name}, not shown");
        }
        // Focus out and in at the prompt: one idle message, and nothing else.
        let r = replay("kaava-env-focus");
        assert!(r.messages.iter().all(|(_, m)| phase(m) == "idle"), "{:?}", r.messages);
    }

    /// A canonical UUID v4 as text: 36 characters, lowercase hex in 8-4-4-4-12 groups, version 4,
    /// variant 10.
    fn is_uuid_v4(s: &str) -> bool {
        let b = s.as_bytes();
        b.len() == 36
            && b.iter().enumerate().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { *c == b'-' } else { matches!(c, b'0'..=b'9' | b'a'..=b'f') })
            && b[14] == b'4'
            && matches!(b[19], b'8' | b'9' | b'a' | b'b')
    }

    #[test]
    fn the_uuid_check_refuses_what_is_not_canonical() {
        assert!(is_uuid_v4("0b6f2c1e-8d1a-4c3e-9f00-1234567890ab"));
        for bad in [
            "0B6F2C1E-8D1A-4C3E-9F00-1234567890AB", // upper case
            "0b6f2c1e8d1a4c3e9f001234567890ab",     // no hyphens
            "0b6f2c1e-8d1a-1c3e-9f00-1234567890ab", // version 1
            "0b6f2c1e-8d1a-4c3e-cf00-1234567890ab", // variant 110
            "0b6f2c1e-8d1a-4c3e-9f00-1234567890a",  // short
            "{0b6f2c1e-8d1a-4c3e-9f00-1234567890ab}",
            "00000001",
        ] {
            assert!(!is_uuid_v4(bad), "{bad}");
        }
    }

    /// Each manager is a run, with an id of its own: canonical, and new for every run (an id from
    /// a counter or a constant would repeat).
    #[test]
    fn every_manager_has_a_run_id_of_its_own() {
        let ids: Vec<String> = (0..4).map(|_| SessionManager::new(1024).run_id().to_owned()).collect();
        for id in &ids {
            assert!(is_uuid_v4(id), "{id}");
        }
        let distinct: std::collections::BTreeSet<&String> = ids.iter().collect();
        assert_eq!(distinct.len(), ids.len(), "{ids:?}");
        let m = SessionManager::new(1024);
        assert_eq!(m.run_id(), m.run_id(), "a run's id changed while it ran");
    }

    /// Session keys are random: over many, every hex digit but the version varies, as for a v4
    /// UUID (a key built from the session id, a clock or a counter would not).
    #[test]
    fn session_keys_are_random_uuids() {
        let keys: Vec<String> = (0..256).map(|_| new_key()).collect();
        assert!(keys.iter().all(|k| is_uuid_v4(k)), "{keys:?}");
        for pos in (0..36).filter(|p| ![8, 13, 14, 18, 19, 23].contains(p)) {
            let seen: std::collections::BTreeSet<u8> = keys.iter().map(|k| k.as_bytes()[pos]).collect();
            assert!(seen.len() >= 8, "digit {pos} barely varies: {seen:?}");
        }
    }

    /// Task 8: a restored shell's attach frame is opened for that attach only (not kept after
    /// it); once continued, its raw ring holds the old screen, the continue reset and the marker
    /// (a client without snapshots replays the same screen) and its engine draws them, under the
    /// same id and key.
    #[test]
    fn a_continued_shell_keeps_its_old_screen_in_its_raw_ring() {
        use crate::state::{Store, records};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let uuid = "00000000-0000-4000-8000-000000000001".to_string();
        let mut e = Engine::new(80, 24);
        e.feed(b"kaava-old-screen\r\nPS C:\\> ");
        e.settle();
        let mut stream = Vec::new();
        e.snapshot(&mut stream);
        let snap = snapshots::Snapshot { stream, cols: 80, rows: 24, stream_offset: 25, kitty_flags: 0, alt_screen: false, width_table: 1 };
        let u = uuid.clone();
        // Its folder is gone by now: it continues in the one it is given, with a line saying so.
        let cwd = dir.path().join("gone").to_string_lossy().into_owned();
        store
            .exec(move |db| {
                let new = records::NewSession { uuid: u.clone(), run_id: "an-earlier-run".into(), program: Program::Shell, cwd, cols: 80, rows: 24, cmdline: "cmd".into() };
                records::session_spawned(db, &new)?;
                snapshots::store(db, &u, &snap)?;
                records::session_exited(db, &u, Some(0))?;
                let tab = kaava_ipc::TabRecord { position: 0, session_key: u.clone(), project: None };
                records::save_layout(db, "desktop", &[tab], &serde_json::json!({}))
            })
            .unwrap();
        let m = SessionManager::new(1 << 20).with_store(store).unwrap();
        let id = *m.sessions.lock().unwrap().keys().next().expect("restored");

        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(id, &backlog).unwrap();
        assert!(m.sessions.lock().unwrap()[&id].restored_frame.is_none(), "the opened screen was kept after its attach");
        backlog.close(&lane);

        let spec = pty::SpawnSpec { program: "cmd.exe".into(), args: vec!["/k".into(), "echo kaava-new-shell".into()], cwd: std::env::temp_dir(), cols: 80, rows: 24, env: None, restored: None };
        let info = m.reopen(id, spec).unwrap();
        assert_eq!((info.session_id, info.key.as_deref(), info.alive), (id, Some(uuid.as_str()), true));
        let a = m.attach(id).unwrap();
        let raw = String::from_utf8_lossy(&a.replay_frame[FRAME_HEADER..]).into_owned();
        let old = raw.find("kaava-old-screen").unwrap_or_else(|| panic!("the raw ring has no old screen: {raw:?}"));
        let marker = raw.find("[Restored ").expect("the raw ring has no marker");
        assert!(old < marker && raw.contains("\x1b[!p"), "{raw:?}");
        let gone = raw.find(" is gone: this shell starts in ").expect("no line about the folder");
        assert!(marker < gone && raw.contains(&std::env::temp_dir().to_string_lossy().into_owned()), "{raw:?}");
        let screen = String::from_utf8_lossy(&a.screen.as_ref().expect("an engine").bytes).into_owned();
        assert!(screen.contains("kaava-old-screen") && screen.contains("[Restored "), "{screen:?}");
        m.kill(id).unwrap();
    }

    /// Review nit: a `reopen` whose shell will not start leaves the session restored, in memory and
    /// in its row (not `live` with nothing running), and it can be tried again.
    #[test]
    fn a_continue_that_cannot_start_leaves_the_session_restored() {
        use crate::state::{Store, records};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let uuid = "00000000-0000-4000-8000-000000000002".to_string();
        let u = uuid.clone();
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        store
            .exec(move |db| {
                let new = records::NewSession { uuid: u.clone(), run_id: "an-earlier-run".into(), program: Program::Shell, cwd, cols: 80, rows: 24, cmdline: "cmd".into() };
                records::session_spawned(db, &new)?;
                records::session_exited(db, &u, Some(3))?;
                let tab = kaava_ipc::TabRecord { position: 0, session_key: u.clone(), project: None };
                records::save_layout(db, "desktop", &[tab], &serde_json::json!({}))
            })
            .unwrap();
        let store2 = Arc::clone(&store);
        let m = SessionManager::new(1 << 20).with_store(store).unwrap();
        let id = *m.sessions.lock().unwrap().keys().next().expect("restored");
        let spec = || pty::SpawnSpec { program: r"C:\no\such\shell.exe".into(), args: vec![], cwd: std::env::temp_dir(), cols: 80, rows: 24, env: None, restored: None };
        assert!(m.reopen(id, spec()).is_err());
        let listed = m.list_with_restored();
        let s = listed.iter().find(|s| s.session_id == id).expect("the session is gone");
        assert!(s.restored.is_some() && !s.alive && s.exit_code == Some(3), "{s:?}");
        let u = uuid.clone();
        let row: (String, Option<u32>, String) = store2.exec(move |db| Ok(db.conn().query_row("SELECT state, exit_code, run_id FROM sessions WHERE uuid = ?1", [&u], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)).unwrap();
        assert_eq!(row, ("exited".to_string(), Some(3), "an-earlier-run".to_string()), "the row was left live");
        let again = format!("{:#}", m.reopen(id, spec()).unwrap_err());
        assert!(!again.contains("not a restored session"), "a second try is refused as if it were not restored: {again}");
    }

    /// The adapters plan, AP14: a Codex tab's row (its agent named, `records::session_agent`) comes
    /// back as an ended Codex tab, a shell on the wire with `agent: codex`, labelled by its adapter;
    /// it is never continued as a shell (its Resume is Codex's). A row of an agent this build has
    /// no adapter for is not brought back.
    #[test]
    fn a_codex_tab_comes_back_as_codexs_and_is_never_continued_as_a_shell() {
        use crate::state::{Store, records};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        store
            .exec(move |db| {
                let mut tabs = Vec::new();
                for (i, (u, agent)) in [("00000000-0000-4000-8000-0000000000c1", "codex"), ("00000000-0000-4000-8000-0000000000c2", "no-such-agent")].into_iter().enumerate() {
                    let new = records::NewSession { uuid: u.into(), run_id: "an-earlier-run".into(), program: Program::Shell, cwd: cwd.clone(), cols: 80, rows: 24, cmdline: "codex".into() };
                    records::session_spawned(db, &new)?;
                    records::session_agent(db, u, agent)?;
                    records::session_exited(db, u, Some(0))?;
                    tabs.push(kaava_ipc::TabRecord { position: i as u32, session_key: u.into(), project: None });
                }
                records::save_layout(db, "desktop", &tabs, &serde_json::json!({}))
            })
            .unwrap();
        let m = SessionManager::new(1 << 20).with_store(store).unwrap();
        let listed = m.list_with_restored();
        assert_eq!(listed.len(), 1, "the unknown agent's row came back: {listed:?}");
        let s = &listed[0];
        assert_eq!((s.program, s.agent.as_deref(), s.title.ends_with("Codex CLI")), (Program::Shell, Some("codex"), true), "{s:?}");
        let spec = pty::SpawnSpec { program: "cmd.exe".into(), args: vec![], cwd: std::env::temp_dir(), cols: 80, rows: 24, env: None, restored: None };
        let refused = format!("{:#}", m.reopen(s.session_id, spec).unwrap_err());
        assert!(refused.contains("only a shell is continued"), "{refused}");
    }

    /// A shell tab that ran a shell profile's command (`kaava_ipc::shell`) comes back as a shell
    /// tab, but is never continued: `reopen` would start PowerShell under cmd's (or WSL's) screen.
    /// A plain shell beside it still is.
    #[test]
    fn a_shell_tab_that_ran_a_command_comes_back_and_is_never_continued_as_powershell() {
        use crate::state::{Store, records};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        store
            .exec(move |db| {
                let mut tabs = Vec::new();
                for (i, (u, command)) in [("00000000-0000-4000-8000-0000000000d1", true), ("00000000-0000-4000-8000-0000000000d2", false)].into_iter().enumerate() {
                    let new = records::NewSession { uuid: u.into(), run_id: "an-earlier-run".into(), program: Program::Shell, cwd: cwd.clone(), cols: 80, rows: 24, cmdline: "cmd.exe".into() };
                    records::session_spawned(db, &new)?;
                    if command {
                        records::session_agent(db, u, records::SHELL_COMMAND)?;
                    }
                    records::session_exited(db, u, Some(0))?;
                    tabs.push(kaava_ipc::TabRecord { position: i as u32, session_key: u.into(), project: None });
                }
                records::save_layout(db, "desktop", &tabs, &serde_json::json!({}))
            })
            .unwrap();
        let m = SessionManager::new(1 << 20).with_store(store).unwrap();
        let listed = m.list_with_restored();
        assert_eq!(listed.len(), 2, "{listed:?}");
        assert!(listed.iter().all(|s| s.program == Program::Shell && s.agent.is_none()), "{listed:?}");
        let spec = || pty::SpawnSpec { program: "cmd.exe".into(), args: vec![], cwd: std::env::temp_dir(), cols: 80, rows: 24, env: None, restored: None };
        let refused = format!("{:#}", m.reopen(listed[0].session_id, spec()).unwrap_err());
        assert!(refused.contains("its shell profile's own program"), "{refused}");
        // The plain shell gets past that check (whatever else it meets: no saved screen here).
        let other = m.reopen(listed[1].session_id, spec()).err().map(|e| format!("{e:#}")).unwrap_or_default();
        assert!(!other.contains("its shell profile's own program"), "{other}");
        m.kill_all();
    }

    /// Review fix 7: the server can tell which attaches need the state thread first, and once one is
    /// prepared, attaching needs no state-thread work.
    #[test]
    fn a_restored_attach_is_prepared_once_and_then_needs_nothing() {
        use crate::state::{Store, records};
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).unwrap());
        let u = "00000000-0000-4000-8000-000000000003".to_string();
        let uu = u.clone();
        store
            .exec(move |db| {
                let new = records::NewSession { uuid: uu.clone(), run_id: "an-earlier-run".into(), program: Program::Shell, cwd: r"C:\x".into(), cols: 80, rows: 24, cmdline: "cmd".into() };
                records::session_spawned(db, &new)?;
                records::session_exited(db, &uu, Some(0))?;
                let tab = kaava_ipc::TabRecord { position: 0, session_key: uu.clone(), project: None };
                records::save_layout(db, "desktop", &[tab], &serde_json::json!({}))
            })
            .unwrap();
        let m = SessionManager::new(1 << 20).with_store(store).unwrap();
        let id = *m.sessions.lock().unwrap().keys().next().expect("restored");
        assert!(m.restored_frame_needed(id));
        m.prepare_restored(id);
        assert!(!m.restored_frame_needed(id), "prepared, and still needing the state thread");
        let backlog = Arc::new(Backlog::new(1 << 20, 1));
        let lane = m.attach_bounded(id, &backlog).unwrap();
        backlog.close(&lane);
        assert!(m.restored_frame_needed(id), "the next attach looks the screen up again");
        assert!(!SessionManager::new(1 << 20).restored_frame_needed(id), "no state database, nothing to prepare");
    }

    // ---------------------------------------------------------------------------------------------
    // The timeline (docs/plans/2026-11-27-review-cards-timeline.md, Task 2).

    /// A manager with a state database and one live session `id` of `program` (no process) whose
    /// row is written; `keeps`: it keeps a timeline.
    fn timeline_session(id: SessionId, program: Program, keeps: bool) -> (SessionManager, Arc<crate::state::Store>, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(crate::state::Store::open(dir.path()).unwrap());
        let uuid = format!("00000000-0000-4000-8000-0000000000{id:02}");
        let m = SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap();
        let (u, run) = (uuid.clone(), m.run_id().to_owned());
        store
            .exec(move |db| {
                let new = records::NewSession { uuid: u, run_id: run, program, cwd: r"C:\proj".into(), cols: 80, rows: 24, cmdline: "claude".into() };
                records::session_spawned(db, &new)
            })
            .unwrap();
        let mut s = Session::new(SessionInfo { program, key: Some(uuid.clone()), ..info(id) }, 80, 24, 1 << 20);
        s.pty = Pty::Released;
        s.store = Some(Arc::clone(&store));
        s.saver = m.saver.clone();
        m.saver.as_ref().unwrap().added(id, true, keeps);
        m.sessions.lock().unwrap().insert(id, s);
        (m, store, uuid, dir)
    }

    /// The triggers of session `uuid`'s stored frames, oldest first, once the state thread has
    /// written everything handed to it.
    fn stored_triggers(store: &crate::state::Store, uuid: &str) -> Vec<Trigger> {
        let u = uuid.to_owned();
        store.exec(move |db| Ok(timeline::store::list(db, &u)?.into_iter().map(|r| r.trigger).collect())).unwrap()
    }

    fn deliver_and_settle(m: &SessionManager, id: SessionId, bytes: &[u8], at: Instant) {
        let mut map = m.sessions.lock().unwrap();
        let s = map.get_mut(&id).unwrap();
        s.deliver(Chunk::new(id, bytes), at);
        s.pump_signals(at + crate::signals::HOLD + MS);
    }

    /// A turn: working (a spinner title), then idle (`✳`): one turn-end frame, of the screen as it
    /// was then; a permission prompt (`✳`, the cursor hidden): one Needs-you frame; the user's
    /// prompt: one frame a second after its Enter (on the saver's own thread, waited for at most
    /// 10 s); the exit: one more.
    #[test]
    fn an_agent_tabs_turn_end_needs_you_prompt_and_exit_are_captured() {
        let (m, store, uuid, _dir) = timeline_session(1, Program::Claude, true);
        let t0 = Instant::now();
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} Fixing\x07\x1b[?25lreading src/a.rs\r\n".as_bytes(), t0);
        assert_eq!(m.timeline_frames(), 0, "working is no turn end");
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} Fixing\x07\x1b[?25hDONE-MARK\r\n> ".as_bytes(), t0 + Duration::from_secs(1));
        assert_eq!(m.timeline_frames(), 1);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} Fixing\x07".as_bytes(), t0 + Duration::from_secs(2));
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} Fixing\x07\x1b[?25lAllow?".as_bytes(), t0 + Duration::from_secs(3));
        assert_eq!(m.timeline_frames(), 2, "a Needs you");
        m.saver.as_ref().unwrap().input(1, b"go on\r", Instant::now());
        let deadline = Instant::now() + Duration::from_secs(10);
        while m.timeline_frames() < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(m.timeline_frames(), 3, "no prompt frame within 10 s");
        {
            let mut map = m.sessions.lock().unwrap();
            let s = map.get_mut(&1).unwrap();
            m.saver.as_ref().unwrap().exited(s, Instant::now());
        }
        assert_eq!(stored_triggers(&store, &uuid), [Trigger::TurnEnd, Trigger::NeedsYou, Trigger::Prompt, Trigger::Exit]);
        let u = uuid.clone();
        let first = store.exec(move |db| timeline::store::load(db, &u, 1).map_err(|e| anyhow!("{e:?}"))).unwrap().unwrap();
        let text: String = first.lines.iter().flatten().map(|r| r.text.as_str()).collect();
        assert!(text.contains("DONE-MARK") && !text.contains("Allow?"), "the turn end's frame is not the screen at the turn end: {text:?}");
    }

    /// V2: a shell tab (no timeline by default), and an agent tab whose screen is not saved (P5),
    /// take no frame through the same events.
    #[test]
    fn a_shell_tab_and_an_unsaved_tab_take_no_frame() {
        for (program, keeps, save) in [(Program::Shell, false, true), (Program::Claude, true, false)] {
            let (m, store, uuid, _dir) = timeline_session(1, program, keeps);
            if !save {
                m.set_save_screen(1, false).unwrap();
            }
            let t0 = Instant::now();
            deliver_and_settle(&m, 1, "\x1b]0;\u{2810} x\x07".as_bytes(), t0);
            deliver_and_settle(&m, 1, "\x1b]0;\u{2733} x\x07".as_bytes(), t0 + Duration::from_secs(1));
            m.saver.as_ref().unwrap().input(1, b"go\r", Instant::now());
            {
                let mut map = m.sessions.lock().unwrap();
                m.saver.as_ref().unwrap().exited(map.get_mut(&1).unwrap(), Instant::now());
            }
            assert_eq!((m.timeline_frames(), stored_triggers(&store, &uuid).len()), (0, 0), "{program:?}");
            assert_eq!(m.saver.as_ref().unwrap().state.lock().unwrap().next(), None, "{program:?}: a deadline armed");
        }
    }

    /// The adapters plan, Task A1 (Part A's one change of behaviour): a shell tab that keeps a
    /// timeline (its project turned shells on) has no phase rule, so a title that starts with a
    /// glyph and a space (a prompt theme's `⠐ build`) is no turn, and a hidden cursor (a pager, a
    /// progress bar) no Needs you: no frame for either. Its prompt and its exit still take theirs.
    /// (Before the seam, Claude's rule read it: a turn end and a Needs you.)
    #[test]
    fn a_shell_tab_keeping_a_timeline_has_no_turns_and_no_needs_you() {
        let (m, store, uuid, _dir) = timeline_session(1, Program::Shell, true);
        store.exec(|db| timeline::store::set_project_keeps(db, r"C:\proj", true, true)).unwrap();
        let t0 = Instant::now();
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} build\x07working\r\n".as_bytes(), t0);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} build\x07done\r\n> ".as_bytes(), t0 + Duration::from_secs(1));
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} build\x07\x1b[?25lmore?".as_bytes(), t0 + Duration::from_secs(2));
        assert_eq!(m.timeline_frames(), 0, "a shell's title or cursor read as a turn end or a Needs you");
        m.saver.as_ref().unwrap().input(1, b"ls\r", Instant::now());
        let deadline = Instant::now() + Duration::from_secs(10);
        while m.timeline_frames() < 1 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        {
            let mut map = m.sessions.lock().unwrap();
            m.saver.as_ref().unwrap().exited(map.get_mut(&1).unwrap(), Instant::now());
        }
        assert_eq!(stored_triggers(&store, &uuid), [Trigger::Prompt, Trigger::Exit], "its prompt and its exit are still taken");
        // The same bytes in a Claude tab are a turn end and a Needs you (the rule is Claude's).
        let (m, _store, _uuid, _dir) = timeline_session(1, Program::Claude, true);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} build\x07working\r\n".as_bytes(), t0);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} build\x07done\r\n> ".as_bytes(), t0 + Duration::from_secs(1));
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} build\x07\x1b[?25lmore?".as_bytes(), t0 + Duration::from_secs(2));
        assert_eq!(m.timeline_frames(), 2);
    }

    /// V2 and V4: an agent tab at its prompt, its clock redrawn every second for 10 (virtual)
    /// minutes: no frame, and no timeline deadline is ever armed.
    #[test]
    fn an_agent_at_its_prompt_arms_nothing_for_ten_minutes() {
        let (m, _store, _uuid, _dir) = timeline_session(1, Program::Claude, true);
        let t0 = Instant::now();
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} idle\x07".as_bytes(), t0);
        let mut armed = 0;
        for sec in 1..=600u64 {
            deliver_and_settle(&m, 1, format!("\r{sec:04}").as_bytes(), t0 + Duration::from_secs(sec));
            let st = m.saver.as_ref().unwrap().state.lock().unwrap();
            armed += usize::from(st.timeline.get(&1).unwrap().deadline().is_some());
        }
        assert_eq!((m.timeline_frames(), armed), (0, 0));
    }

    // ---- The timeline's hub and protocol (the review cards plan, §2.5 and §4) ----

    /// The notes the hub is told, collected.
    fn noted(m: &SessionManager) -> Arc<Mutex<Vec<timeline::hub::Note>>> {
        let notes = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&notes);
        m.timeline_on(Arc::new(move |n| into.lock().unwrap().push(n)));
        notes
    }

    /// A turn end is told at once (the hub's git round), and each frame stored once it is (its live
    /// event), with its seq, time and trigger; a Needs you is a frame only. At a prompt for 10
    /// (virtual) minutes nothing is told (V2).
    #[test]
    fn the_hub_is_told_each_turn_end_and_each_frame_stored() {
        use timeline::hub::Note;
        let (m, store, uuid, _dir) = timeline_session(1, Program::Claude, true);
        let notes = noted(&m);
        let t0 = Instant::now();
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} idle\x07".as_bytes(), t0);
        for sec in 1..=600u64 {
            deliver_and_settle(&m, 1, format!("\r{sec:04}").as_bytes(), t0 + Duration::from_secs(sec));
        }
        assert!(notes.lock().unwrap().is_empty(), "told something at a prompt");
        let t1 = t0 + Duration::from_secs(601);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} Fixing\x07work\r\n".as_bytes(), t1);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} Fixing\x07DONE\r\n> ".as_bytes(), t1 + Duration::from_secs(1));
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} Fixing\x07".as_bytes(), t1 + Duration::from_secs(2));
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} Fixing\x07\x1b[?25lAllow?".as_bytes(), t1 + Duration::from_secs(3));
        stored_triggers(&store, &uuid); // the state thread has written (and told) both
        let got = notes.lock().unwrap().clone();
        assert_eq!(got.iter().filter(|n| matches!(n, Note::TurnEnd(1))).count(), 1, "{got:?}");
        let frames: Vec<(i64, Trigger)> = got.iter().filter_map(|n| if let Note::Frame(1, r) = n { Some((r.seq, r.trigger)) } else { None }).collect();
        assert_eq!(frames, [(1, Trigger::TurnEnd), (2, Trigger::NeedsYou)]);
        assert!(matches!(got[0], Note::TurnEnd(1)), "the turn end is told before its frame is written: {got:?}");
        // A frame that may not be written when it comes to be (the restore mode changed in the
        // database only): its turn end is told, no frame is.
        store.exec(|db| records::set_setting(db, "restore_mode", "tabs")).unwrap();
        notes.lock().unwrap().clear();
        let t2 = t1 + Duration::from_secs(4);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} Fixing\x07\x1b[?25h".as_bytes(), t2);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} Fixing\x07again\r\n> ".as_bytes(), t2 + Duration::from_secs(1));
        assert_eq!(stored_triggers(&store, &uuid).len(), 2, "a frame written though it may not be");
        let got = notes.lock().unwrap().clone();
        assert_eq!(got, [Note::TurnEnd(1)], "a frame told that was never written");
    }

    /// `timeline_open`'s listing: the frames and the git points, oldest first, each kind naming its
    /// track; `timeline_at`: a frame as Peek's screen and a point, each absent when gone.
    #[test]
    fn the_timeline_lists_frames_and_points_and_opens_one_of_each() {
        let (m, store, uuid, _dir) = timeline_session(1, Program::Claude, true);
        let t0 = Instant::now();
        deliver_and_settle(&m, 1, "\x1b]0;\u{2810} Fixing\x07work\r\n".as_bytes(), t0);
        deliver_and_settle(&m, 1, "\x1b]0;\u{2733} Fixing\x07FRAME-DONE\r\n> ".as_bytes(), t0 + Duration::from_secs(1));
        stored_triggers(&store, &uuid);
        let u = uuid.clone();
        let point = kaava_ipc::GitPoint { head: Some("a1b2c3d".into()), ..kaava_ipc::GitPoint::default() };
        let p = point.clone();
        store.exec(move |db| timeline::points::store(db, &u, &p)).unwrap().unwrap();
        let kaava_ipc::ServerMsg::Timeline { session_id: 1, events, earlier: 0 } = timeline::listing(&m, 1).unwrap() else { panic!("not a listing") };
        assert_eq!(events.iter().map(|e| (e.kind, e.reference)).collect::<Vec<_>>(), [(kaava_ipc::TimelineKind::TurnEnd, 1), (kaava_ipc::TimelineKind::Status, 1)]);
        assert!(events[0].at <= events[1].at);
        let kaava_ipc::ServerMsg::TimelineAt { frame: Some(f), git: Some(g), .. } = timeline::at(&m, 1, Some(1), Some(1)).unwrap() else { panic!("not both") };
        let text: String = f.screen.lines.iter().flatten().map(|r| r.3.as_str()).collect();
        assert!(text.contains("FRAME-DONE"), "{text:?}");
        assert_eq!((f.kind, f.reference, g.point), (kaava_ipc::TimelineKind::TurnEnd, 1, point));
        assert_eq!(timeline::at(&m, 1, Some(2), Some(9)).unwrap(), kaava_ipc::ServerMsg::TimelineAt { session_id: 1, frame: None, git: None }, "a frame or point that is not there");
        assert_eq!(timeline::at(&m, 1, None, None).unwrap(), kaava_ipc::ServerMsg::TimelineAt { session_id: 1, frame: None, git: None });
        assert!(timeline::listing(&m, 7).is_err(), "an unknown session");
    }

    // ---------------------------------------------------------------------------------------------
    // Peek (the Spy plan, Task 6; crate::peek).

    /// A manager whose Peek fires only when a test says (no thread), with one live session `id`
    /// (no process) of `cols` x `rows`.
    fn peek_session(id: SessionId, cols: u16, rows: u16) -> SessionManager {
        let mut m = SessionManager::new(1 << 20);
        m.peeks = Arc::new(PeekTimers::new(&m.sessions, true));
        let mut s = Session::new(info(id), cols, rows, 1 << 20);
        s.pty = Pty::Released;
        m.sessions.lock().unwrap().insert(id, s);
        m
    }

    /// What a test sink was sent, each with whether the `sessions` lock was free then.
    type PeekGot = Arc<Mutex<Vec<(kaava_ipc::ServerMsg, bool)>>>;

    /// A sink that keeps what it is sent, and whether the `sessions` lock was free each time.
    fn peek_sink(m: &SessionManager, conn: usize) -> (peek::Sink, PeekGot) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let (g, sessions) = (Arc::clone(&got), Arc::downgrade(&m.sessions));
        let sink = peek::Sink::new(conn, move |msg| {
            let free = sessions.upgrade().is_some_and(|s| s.try_lock().is_ok());
            g.lock().unwrap().push((msg, free));
            true
        });
        (sink, got)
    }

    fn peek_texts(got: &Mutex<Vec<(kaava_ipc::ServerMsg, bool)>>) -> Vec<String> {
        got.lock()
            .unwrap()
            .iter()
            .map(|(m, _)| match m {
                kaava_ipc::ServerMsg::Peek { screen, .. } => screen.lines.iter().map(|l| l.iter().map(|r| r.3.as_str()).collect::<String>()).collect::<Vec<_>>().join("|"),
                other => panic!("not a peek: {other:?}"),
            })
            .collect()
    }

    /// No peek open: output arms nothing, starts no thread and sends nothing; the session holds no
    /// Peek timer (the cost of Peek when no preview is open is one `None` check per chunk).
    #[test]
    fn with_no_peek_open_output_costs_peek_nothing() {
        let m = SessionManager::new(1 << 20);
        let mut s = Session::new(info(1), 20, 3, 1 << 20);
        s.pty = Pty::Released;
        m.sessions.lock().unwrap().insert(1, s);
        let t0 = Instant::now();
        for i in 0..200u64 {
            deliver_at(&m.sessions, 1, format!("line {i}\r\n").as_bytes(), t0 + Duration::from_millis(i));
        }
        assert_eq!((m.peeks(), m.peek_frames(), m.peek_thread_started()), ((0, 0), 0, false));
        assert!(m.sessions.lock().unwrap()[&1].peek.is_none());
    }

    /// The screen at once; nothing while quiet; the next frame only after output, and only once a
    /// quarter second has passed at 4 fps; built and sent with the `sessions` lock free.
    #[test]
    fn a_peek_sends_the_screen_at_once_then_on_output_paced() {
        let m = peek_session(1, 20, 3);
        deliver_at(&m.sessions, 1, b"hello", Instant::now());
        let (sink, got) = peek_sink(&m, 1);
        m.peek_start(sink, 1, 4).unwrap();
        let t0 = Instant::now();
        assert_eq!(peek_texts(&got), ["hello||"]);
        assert_eq!(m.peeks(), (1, 0), "quiet: nothing armed");
        assert_eq!(m.peeks.fire(&m.sessions, t0 + Duration::from_secs(5)), 0);
        deliver_at(&m.sessions, 1, b" world", t0 + Duration::from_millis(10));
        assert_eq!(m.peeks(), (1, 1));
        assert_eq!(m.peeks.fire(&m.sessions, t0 + Duration::from_millis(200)), 0, "not yet due");
        assert_eq!(m.peeks.fire(&m.sessions, t0 + Duration::from_millis(260)), 1);
        assert_eq!(peek_texts(&got)[1], "hello world||");
        assert!(got.lock().unwrap().iter().all(|(_, free)| *free), "a frame built or sent under the sessions lock");
        assert_eq!(m.peeks(), (1, 0));
        assert_eq!(m.peek_frames(), 2);
    }

    /// A stop disarms the deadline and takes the timer off the session; output after it sends
    /// nothing. Another connection's peek of the same session keeps it peeked.
    #[test]
    fn peek_stop_disarms_and_frees_the_session() {
        let m = peek_session(1, 20, 3);
        let ((a, got_a), (b, got_b)) = (peek_sink(&m, 1), peek_sink(&m, 2));
        m.peek_start(a, 1, 4).unwrap();
        m.peek_start(b, 1, 2).unwrap();
        let t0 = Instant::now();
        deliver_at(&m.sessions, 1, b"x", t0);
        assert_eq!(m.peeks(), (2, 2));
        m.peek_stop(1, 1);
        assert_eq!(m.peeks(), (1, 1));
        assert!(m.sessions.lock().unwrap()[&1].peek.is_some(), "still peeked by connection 2");
        m.peek_forget(2);
        assert_eq!(m.peeks(), (0, 0));
        assert!(m.sessions.lock().unwrap()[&1].peek.is_none());
        m.peek_start(peek_sink(&m, 3).0, 1, 4).unwrap();
        m.peek_stop(3, 1);
        assert!(m.sessions.lock().unwrap()[&1].peek.is_none(), "the last stop takes the timer off the session");
        deliver_at(&m.sessions, 1, b"y", t0 + Duration::from_millis(1));
        assert_eq!(m.peeks.fire(&m.sessions, t0 + Duration::from_secs(5)), 0);
        assert_eq!((got_a.lock().unwrap().len(), got_b.lock().unwrap().len()), (1, 1), "the first frames only");
    }

    /// The alternate screen is the picture while the program is on it, and the main one after.
    #[test]
    fn a_peek_shows_the_alternate_screen_while_the_program_is_on_it() {
        let m = peek_session(1, 20, 2);
        deliver_at(&m.sessions, 1, b"main", Instant::now());
        let (sink, got) = peek_sink(&m, 1);
        m.peek_start(sink, 1, 4).unwrap();
        let t0 = Instant::now();
        deliver_at(&m.sessions, 1, b"\x1b[?1049h\x1b[Halt", t0);
        m.peeks.fire(&m.sessions, t0 + Duration::from_secs(1));
        deliver_at(&m.sessions, 1, b"\x1b[?1049l", t0 + Duration::from_secs(2));
        m.peeks.fire(&m.sessions, t0 + Duration::from_secs(3));
        assert_eq!(peek_texts(&got), ["main|", "alt|", "main|"]);
        let alts: Vec<bool> = got.lock().unwrap().iter().map(|(m, _)| matches!(m, kaava_ipc::ServerMsg::Peek { screen, .. } if screen.alt)).collect();
        assert_eq!(alts, [false, true, false]);
    }

    /// Refused: no session, a 5th session on one connection, an fps of 0; none of them opens one.
    #[test]
    fn a_peek_past_the_limits_is_refused() {
        let m = peek_session(1, 20, 2);
        for id in 2..=5 {
            let mut s = Session::new(info(id), 20, 2, 1 << 20);
            s.pty = Pty::Released;
            m.sessions.lock().unwrap().insert(id, s);
        }
        let (sink, got) = peek_sink(&m, 1);
        assert!(m.peek_start(sink.clone(), 9, 4).unwrap_err().to_string().contains("no session 9"));
        for id in 1..=4 {
            m.peek_start(sink.clone(), id, 4).unwrap();
        }
        assert!(m.peek_start(sink.clone(), 5, 4).unwrap_err().to_string().contains("at most 4"));
        assert!(m.sessions.lock().unwrap()[&5].peek.is_none());
        assert!(m.peek_start(peek_sink(&m, 2).0, 5, 0).is_err());
        assert_eq!((m.peeks().0, got.lock().unwrap().len()), (4, 4));
    }

    /// The real thread: a peek of a session that keeps writing gets frames by itself, at most 4 a
    /// second; once stopped, none (waits bounded: 2 s of output, then 0.5 s of silence).
    #[test]
    fn the_peek_thread_paces_a_live_session_and_goes_quiet_when_stopped() {
        let mut m = peek_session(1, 40, 3);
        m.peeks = Arc::new(PeekTimers::new(&m.sessions, false));
        let (sink, got) = peek_sink(&m, 1);
        m.peek_start(sink, 1, 4).unwrap();
        let start = Instant::now();
        let mut i = 0u64;
        while start.elapsed() < Duration::from_secs(2) {
            deliver_at(&m.sessions, 1, format!("\r{i:08}").as_bytes(), Instant::now());
            i += 1;
            std::thread::sleep(Duration::from_millis(5));
        }
        let n = got.lock().unwrap().len();
        assert!((5..=10).contains(&n), "{n} frames in 2 s at 4 fps (the first at the start)");
        m.peek_stop(1, 1);
        std::thread::sleep(Duration::from_millis(100));
        let after = got.lock().unwrap().len();
        for _ in 0..50 {
            deliver_at(&m.sessions, 1, b"more", Instant::now());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(got.lock().unwrap().len(), after, "a frame after peek_stop");
        assert_eq!(m.peeks(), (0, 0));
    }

    // ---- The send primitive (the controller plan, M1.1; compose.rs) ----

    /// Claude's screens: at its prompt (bracketed paste on), working, and waiting on the user.
    const AT_PROMPT: &str = "\x1b]2;\u{2733} Claude Code\x07\x1b[?25h\x1b[?2004h";
    const BUSY: &str = "\x1b]2;\u{2736} Claude Code\x07\x1b[?25h";
    const WAITING: &str = "\x1b]2;\u{2733} Claude Code\x07\x1b[?25l";

    /// Session 1, a Claude tab with link `link`, at its prompt (settled at `t0` + HOLD), and the
    /// receiver of what its writer is given.
    fn claude_tab(link: LinkState) -> (SessionManager, mpsc::Receiver<Vec<u8>>, Instant) {
        let (m, input) = manager_with_input(1 << 20);
        {
            let mut map = m.sessions.lock().unwrap();
            let s = map.get_mut(&1).unwrap();
            s.info.program = Program::Claude;
            s.links = Some(Arc::clone(&m.links));
        }
        m.links.links.lock().unwrap().insert(1, AgentLink { state: link, conversation_id: None, cwd: None });
        let t0 = Instant::now();
        settle(&m, AT_PROMPT, t0);
        (m, input, t0)
    }

    /// Output delivered at `at`, settled (its signals held for HOLD).
    fn settle(m: &SessionManager, screen: &str, at: Instant) {
        deliver_at(&m.sessions, 1, screen.as_bytes(), at);
        fire_signals(&m.sessions, &[1], at + crate::signals::HOLD);
    }

    /// The receipts sent so far, as "id session state [reason]".
    fn receipts(b: &Backlog) -> Vec<String> {
        b.write(usize::MAX)
            .into_iter()
            .filter_map(|t| {
                let v: serde_json::Value = serde_json::from_str(&t).ok()?;
                (v["type"] == "receipt").then(|| format!("{} {} {}{}", v["id"].as_str().unwrap(), v["session_id"], v["state"].as_str().unwrap(), v["reason"].as_str().map(|r| format!(" {r}")).unwrap_or_default()))
            })
            .collect()
    }

    const PASTE_HI: &str = "\x1b[200~hi\x1b[201~\r";

    /// C2 and C1's Idle case: an idle linked Claude tab gets exactly the paste and its Enter, once;
    /// Kaava's own paste is no draft, so a second message goes too. A bad message types nothing.
    #[test]
    fn a_message_is_typed_exactly_once_into_an_idle_claude_tab() {
        let (m, input, _) = claude_tab(LinkState::Linked);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        m.compose("m1", &[1], "hi", true, &b).unwrap();
        assert_eq!(sent_to_program(&input), PASTE_HI);
        m.compose("m2", &[1, 1], "again", true, &b).unwrap();
        assert_eq!(sent_to_program(&input), "\x1b[200~again\x1b[201~\r", "Kaava's own paste was taken for the user's draft");
        assert_eq!(receipts(&b), ["m1 1 sent", "m2 1 sent"]);
        assert!(m.compose("bad id", &[1], "hi", true, &b).unwrap_err().to_string().contains("bad message id"));
        assert!(m.compose("m3", &[1], "a\x1b[201~b", true, &b).is_err());
        assert_eq!((sent_to_program(&input), receipts(&b)), (String::new(), vec![]), "a refused message typed something");
    }

    /// C1: a draft, a key just pressed, Needs you, a shell, an unknown session, a slash command to
    /// many: 0 bytes, each named.
    #[test]
    fn a_refused_recipient_gets_no_byte() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let _ = m.send_input(1, b"half a prompt".to_vec()); // the user's draft (no process here: not written)
        m.compose("draft", &[1], "hi", true, &b).unwrap();
        let _ = m.send_input(1, b"\r".to_vec()); // sent: no draft now, but a key just now
        m.compose("typing", &[1], "hi", true, &b).unwrap();
        m.sessions.lock().unwrap().get_mut(&1).unwrap().draft = Draft::default();
        settle(&m, WAITING, t0 + Duration::from_secs(1));
        m.compose("needs", &[1], "hi", true, &b).unwrap();
        m.compose("unknown", &[9], "hi", true, &b).unwrap();
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(2));
        m.compose("many", &[1, 9], "/clear", true, &b).unwrap();
        settle(&m, "\x1b[?2004l", t0 + Duration::from_secs(3)); // its program turned bracketed paste off
        m.compose("nopaste", &[1], "hi", true, &b).unwrap();
        m.sessions.lock().unwrap().get_mut(&1).unwrap().info.program = Program::Shell;
        m.compose("shell", &[1], "hi", true, &b).unwrap();
        assert_eq!(sent_to_program(&input), "", "a byte typed into a refused recipient");
        assert_eq!(
            receipts(&b),
            ["draft 1 skipped draft", "typing 1 skipped typing", "needs 1 skipped needs_you", "unknown 9 skipped no_session", "many 1 skipped command_to_many", "many 9 skipped no_session", "nopaste 1 skipped no_bracketed_paste", "shell 1 skipped not_claude"]
        );
    }

    /// C3: a Working tab's message waits, and is typed when it settles Idle (not before), after
    /// every check again; while it waits, a Needs you keeps it waiting; one message per tab.
    #[test]
    fn a_held_message_is_typed_at_the_settled_idle_and_never_into_needs_you() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        settle(&m, BUSY, t0 + Duration::from_secs(1));
        m.compose("m1", &[1], "hi", true, &b).unwrap();
        m.compose("m2", &[1], "too", true, &b).unwrap();
        let t1 = t0 + Duration::from_secs(2);
        settle(&m, WAITING, t1);
        assert_eq!(sent_to_program(&input), "", "typed while working, or into Needs you");
        let t2 = t1 + Duration::from_secs(1);
        deliver_at(&m.sessions, 1, AT_PROMPT.as_bytes(), t2);
        fire_signals(&m.sessions, &[1], t2 + crate::signals::HOLD - MS);
        assert_eq!(sent_to_program(&input), "", "typed before Idle had settled");
        fire_signals(&m.sessions, &[1], t2 + crate::signals::HOLD);
        assert_eq!(sent_to_program(&input), PASTE_HI);
        fire_signals(&m.sessions, &[1], t2 + 2 * crate::signals::HOLD);
        assert_eq!(sent_to_program(&input), "", "typed twice");
        assert_eq!(receipts(&b), ["m1 1 held working", "m2 1 skipped already_holding", "m1 1 held settling", "m1 1 held needs_you", "m1 1 held settling", "m1 1 sent"]);
    }

    /// M1.2 through the manager: a typed message is awaited by the receipts; the Spy's prompt
    /// delivers it, and the tab's settled spinner after it starts it. A held one is awaited only
    /// once typed. Never Delivered from the screen alone.
    #[test]
    fn a_typed_message_gets_its_transcript_receipts() {
        use claude_agent::tail::{Prompt, prompt_hash};
        let (m, _input, t0) = claude_tab(LinkState::Linked);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let start = claude_agent::clock::now_ms();
        m.compose("m1", &[1], "fix it\nplease", true, &b).unwrap();
        assert_eq!(m.receipts().pending(), 1);
        settle(&m, BUSY, t0 + Duration::from_secs(1));
        assert_eq!(receipts(&b), ["m1 1 sent"], "a receipt from the screen alone");
        m.receipts().prompts(1, &[Prompt { hash: prompt_hash("fix it\nplease"), at: Some(start), queued: false, alt: None }]);
        assert_eq!(receipts(&b), ["m1 1 delivered", "m1 1 started"]);
        assert!(m.receipts().asked_since(1, Some(start)));
        m.compose("m2", &[1], "next", true, &b).unwrap();
        assert_eq!(m.receipts().pending(), 0, "a held message awaited before it was typed");
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(2));
        assert_eq!(m.receipts().pending(), 1);
        assert_eq!(receipts(&b), ["m2 1 held working", "m2 1 held settling", "m2 1 sent"]);
    }

    /// "Send now": a held message goes into the Working tab at once (Claude queues it); a cancelled
    /// one never goes; an end skips it.
    #[test]
    fn a_held_message_can_be_sent_now_cancelled_or_ended() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        settle(&m, BUSY, t0 + Duration::from_secs(1));
        m.compose("now", &[1], "hi", true, &b).unwrap();
        m.send_held("other", 1);
        assert_eq!(sent_to_program(&input), "", "another message's Send now sent this one");
        m.send_held("now", 1);
        assert_eq!(sent_to_program(&input), PASTE_HI);
        m.compose("cancel", &[1], "hi", true, &b).unwrap();
        m.cancel_held("cancel", 1);
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(2));
        assert_eq!(sent_to_program(&input), "", "a cancelled message was typed");
        settle(&m, BUSY, t0 + Duration::from_secs(3));
        m.compose("ends", &[1], "hi", true, &b).unwrap();
        record_exit(&m.sessions, 1, Some(0));
        assert_eq!(receipts(&b), ["now 1 held working", "now 1 sent", "cancel 1 held working", "cancel 1 cancelled", "ends 1 held working", "ends 1 skipped ended"]);
        m.compose("after", &[1], "hi", true, &b).unwrap();
        assert_eq!((sent_to_program(&input), receipts(&b)), (String::new(), vec!["after 1 skipped ended".to_string()]));
    }

    /// MC7's new tab: a message for a tab still starting waits for its link, and is typed once it
    /// is linked at its prompt; one that may not wait is skipped.
    #[test]
    fn a_message_for_a_starting_tab_waits_for_its_link() {
        let (m, input, _) = claude_tab(LinkState::Pending);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        m.compose("now", &[1], "hi", false, &b).unwrap();
        m.compose("wait", &[1], "hi", true, &b).unwrap();
        assert_eq!(sent_to_program(&input), "");
        m.links.changed(1, LinkChange::Linked { id: "c0ffee00-0000-4000-8000-000000000000".into(), cwd: None, new_conversation: true });
        assert_eq!(sent_to_program(&input), PASTE_HI);
        assert_eq!(receipts(&b), ["now 1 skipped starting", "wait 1 held starting", "wait 1 sent"]);
    }

    /// C1's race: the check and the write are one hold of the `sessions` lock, so a state that
    /// turns Needs you between them can't be typed into: nothing else gets the lock between them.
    #[test]
    fn nothing_changes_between_the_check_and_the_write() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let flipped = Arc::new(AtomicBool::new(false));
        let f = Arc::clone(&flipped);
        *m.between.lock().unwrap() = Some(Box::new(move |sessions: &Sessions| {
            // Another thread's output (a permission dialog) wants the lock now.
            if let Ok(mut map) = sessions.try_lock() {
                let s = map.get_mut(&1).unwrap();
                s.deliver(Chunk::new(1, WAITING.as_bytes()), t0 + Duration::from_secs(1));
                s.pump_signals(t0 + Duration::from_secs(2));
                f.store(true, Ordering::SeqCst);
            }
        }));
        m.compose("m1", &[1], "hi", true, &b).unwrap();
        assert!(!flipped.load(Ordering::SeqCst), "the state changed between the check and the write");
        assert_eq!(sent_to_program(&input), PASTE_HI);
    }

    /// The send primitive for other features: their own rule over the same facts, checked and
    /// written in one hold.
    #[test]
    fn type_checked_writes_only_on_its_rules_type() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let working_only = |r: &Recipient| if r.phase == Some(timeline::capture::Phase::Working) { Verdict::Type } else { Verdict::Skip(kaava_ipc::ReceiptReason::NeedsYou) };
        assert_eq!(m.type_checked(1, b"\x1b", working_only), Verdict::Skip(kaava_ipc::ReceiptReason::NeedsYou));
        settle(&m, BUSY, t0 + Duration::from_secs(1));
        assert_eq!(m.type_checked(1, b"\x1b", working_only), Verdict::Type);
        assert_eq!(m.type_checked(7, b"\x1b", working_only), Verdict::Skip(kaava_ipc::ReceiptReason::NoSession));
        assert_eq!(sent_to_program(&input), "\x1b");
    }

    // ---- Kaava Remote's typing (docs/design/phone-remote, section 10.3) ----

    fn remote(id: &str, items: Vec<kaava_ipc::RemoteItem>, rows: &[(u16, &str)], not_asking: bool) -> kaava_ipc::RemoteInput {
        let rows = rows.iter().map(|(row, text)| kaava_ipc::GuardRow { row: *row, text: (*text).into() }).collect();
        kaava_ipc::RemoteInput { session_id: 1, id: id.into(), items, guard: kaava_ipc::RemoteGuard { rows, not_asking }, photos: vec![] }
    }
    fn enter() -> Vec<kaava_ipc::RemoteItem> {
        vec![kaava_ipc::RemoteItem::Key { name: kaava_ipc::RemoteKey::Enter }]
    }
    const QUESTION: &str = "\x1b[2J\x1b[HRun npm install?\r\n\x1b[7m\u{276f} 1. Yes\x1b[m\r\n  2. No";

    /// An answer goes only while the screen still shows the question that was read, the marked row
    /// with it: another question, or the mark moved, and nothing is written.
    #[test]
    fn a_remote_answer_goes_only_to_the_question_that_was_read() {
        use kaava_ipc::RemoteRefusal as No;
        let (m, input, t0) = claude_tab(LinkState::Linked);
        settle(&m, &format!("{QUESTION}{WAITING}"), t0 + Duration::from_secs(1));
        let seen = [(0, "Run npm install?"), (1, "\u{276f} 1. Yes"), (2, "  2. No")];
        assert_eq!(m.remote_input(&remote("a", enter(), &[(0, "Run rm -r?"), seen[1]], false)), Err(No::Changed));
        assert_eq!(m.remote_input(&remote("a", enter(), &[(1, "  1. Yes")], false)), Err(No::Changed), "not the marked row");
        assert_eq!(m.remote_input(&remote("a", enter(), &[(99, "")], false)), Err(No::Changed), "no such row");
        assert_eq!(sent_to_program(&input), "", "a refused answer was typed");
        assert_eq!(m.remote_input(&remote("a", enter(), &seen, false)), Ok(()));
        assert_eq!(sent_to_program(&input), "\r");
        settle(&m, "\x1b[HRun git push?   ", t0 + Duration::from_secs(5));
        assert_eq!(m.remote_input(&remote("b", enter(), &seen, false)), Err(No::Changed));
        assert_eq!(sent_to_program(&input), "");
    }

    /// A scroll reaches a full screen program and nothing else, and never one that is asking.
    #[test]
    fn a_scroll_goes_to_a_full_screen_program_that_is_not_asking() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        m.view_scroll(1, -3);
        assert_eq!(sent_to_program(&input), "", "its history is the terminal's own");
        settle(&m, "\x1b[?1049h\x1b[?1000h\x1b[?1006h", t0 + Duration::from_secs(1));
        m.view_scroll(1, -3);
        let sent = sent_to_program(&input);
        assert!(sent.starts_with("\x1b[<64;") && sent.ends_with('M'), "{sent:?}");
        deliver_at(&m.sessions, 1, WAITING.as_bytes(), t0 + Duration::from_secs(2));
        m.view_scroll(1, -3);
        m.view_scroll(9, -3);
        assert_eq!(sent_to_program(&input), "");
    }

    /// Text is never sent into a question, not even one drawn a moment ago (not settled yet); a tab
    /// that isn't asking takes it, once for one id.
    #[test]
    fn remote_text_never_answers_a_question_and_is_never_typed_twice() {
        use kaava_ipc::{RemoteItem, RemoteRefusal as No};
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let hi = || vec![RemoteItem::Paste { text: "hi".into(), enter: true, lines: false }];
        assert_eq!(m.remote_input(&remote("a", hi(), &[], true)), Ok(()));
        assert_eq!(m.remote_input(&remote("a", hi(), &[], true)), Ok(()), "asked again: answered, not typed");
        assert_eq!(sent_to_program(&input), PASTE_HI);
        deliver_at(&m.sessions, 1, WAITING.as_bytes(), t0 + Duration::from_secs(2));
        assert_eq!(m.remote_input(&remote("b", hi(), &[], true)), Err(No::Asking), "drawn, not settled");
        fire_signals(&m.sessions, &[1], t0 + Duration::from_secs(2) + crate::signals::HOLD);
        assert_eq!(m.remote_input(&remote("b", hi(), &[], true)), Err(No::Asking));
        assert_eq!(m.remote_input(&kaava_ipc::RemoteInput { session_id: 9, ..remote("c", hi(), &[], false) }), Err(No::NoSession));
        m.sessions.lock().unwrap().get_mut(&1).unwrap().input = None;
        assert_eq!(m.remote_input(&remote("d", hi(), &[], false)), Err(No::Ended));
        assert_eq!(sent_to_program(&input), "");
    }

    /// Claude typed at a shell's prompt, once linked: its state is told (to phones, and as a trigger),
    /// and a question it asks is guarded as a Claude tab's is. Unlinked, the tab is a shell again.
    #[test]
    fn a_claude_typed_in_a_shell_has_its_state_and_its_questions_guarded() {
        use kaava_ipc::{RemoteRefusal as No, RemoteState as S};
        let (m, input, t0) = claude_tab(LinkState::Linked);
        {
            let mut map = m.sessions.lock().unwrap();
            let s = map.get_mut(&1).unwrap();
            s.info.program = Program::Shell;
            s.shell_hub = Some(Arc::downgrade(&m.links));
            s.links = None;
        }
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        m.links.triggers.add(Arc::new(move |x| { t.lock().unwrap().push(x.kind); true }), &[], claude_agent::clock::now_ms());
        let phone = Arc::new(Backlog::new(1 << 20, 0));
        m.tab_states().watch(&phone);
        settle(&m, BUSY, t0 + Duration::from_secs(1));
        settle(&m, WAITING, t0 + Duration::from_secs(2));
        assert_eq!(m.remote_input(&remote("a", enter(), &[], true)), Err(No::Asking));
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(3));
        assert_eq!(m.remote_input(&remote("a", enter(), &[], true)), Ok(()));
        assert_eq!(sent_to_program(&input), "\r");
        settle(&m, BUSY, t0 + Duration::from_secs(4));
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(5));
        assert_eq!(*told.lock().unwrap(), [kaava_ipc::TriggerKind::Done], "Working then its prompt: a Done, as a Claude tab's");
        m.links.links.lock().unwrap().insert(1, AgentLink { state: LinkState::NotLinked, conversation_id: None, cwd: None });
        m.sessions.lock().unwrap()[&1].tell_state();
        let states: Vec<_> = phone
            .write(usize::MAX)
            .into_iter()
            .filter_map(|t| match serde_json::from_str(&t).ok()? {
                kaava_ipc::ServerMsg::TabState { agent, state, .. } => Some((agent, state)),
                _ => None,
            })
            .collect();
        let claude = |s| (Some("claude".to_owned()), Some(s));
        assert_eq!(states, [claude(S::Idle), claude(S::Working), claude(S::NeedsYou), claude(S::Done), claude(S::Working), claude(S::Done), (None, None)]);
    }

    /// A tab whose turn ended while an agent it sent out still works is not done: phones hear how many
    /// work, and the Done is told after the last one's end, once, and not if another has started.
    #[test]
    fn done_is_told_once_the_agents_a_tab_sent_out_are_over() {
        use kaava_ipc::{ChildState as C, SentRun, SpyState};
        let (m, _input, t0) = claude_tab(LinkState::Linked);
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        m.links.triggers.add(Arc::new(move |x| { t.lock().unwrap().push(x.kind); true }), &[], claude_agent::clock::now_ms());
        let phone = Arc::new(Backlog::new(1 << 20, 0));
        m.tab_states().watch(&phone);
        let run = |state| SentRun { id: "r".into(), agent: "codex".into(), label: "x".into(), review: false, state, phase: None, started_at: 1, finished_at: None, folder: None, conversation: None };
        let spy = |states: &[C]| m.links.spy.publish_other(1, SpyState { sent: states.iter().map(|s| run(*s)).collect(), ..SpyState::default() });
        settle(&m, BUSY, t0 + Duration::from_secs(1));
        spy(&[C::Working, C::Working]);
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(2));
        spy(&[C::Done, C::Working]);
        spy(&[C::Done, C::Failed]);
        // Another starts before the wait is over: the first end tells nothing.
        spy(&[C::Done, C::Failed, C::Working]);
        std::thread::sleep(HELPERS_OVER * 2);
        assert!(told.lock().unwrap().is_empty(), "one still works");
        spy(&[C::Done, C::Failed, C::Done]);
        let until = Instant::now() + Duration::from_secs(10);
        while told.lock().unwrap().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(HELPERS_OVER);
        assert_eq!(*told.lock().unwrap(), [kaava_ipc::TriggerKind::Done]);
        let helpers: Vec<_> = phone
            .write(usize::MAX)
            .into_iter()
            .filter_map(|t| match serde_json::from_str(&t).ok()? {
                kaava_ipc::ServerMsg::TabState { state, helpers, .. } => Some((state, helpers)),
                _ => None,
            })
            .collect();
        use kaava_ipc::RemoteState as S;
        assert_eq!(helpers[helpers.len() - 6..], [(Some(S::Idle), 0), (Some(S::Working), 0), (Some(S::Working), 2), (Some(S::Done), 2), (Some(S::Done), 1), (Some(S::Done), 0)]);
    }

    /// The check and the write are one hold of the lock: a question can't be drawn between them.
    #[test]
    fn remote_input_checks_and_writes_in_one_hold_of_the_lock() {
        let (m, input, _) = claude_tab(LinkState::Linked);
        let got_in = Arc::new(AtomicBool::new(false));
        let g = Arc::clone(&got_in);
        *m.between.lock().unwrap() = Some(Box::new(move |sessions: &Sessions| g.store(sessions.try_lock().is_ok(), Ordering::SeqCst)));
        assert_eq!(m.remote_input(&remote("a", enter(), &[], true)), Ok(()));
        assert!(!got_in.load(Ordering::SeqCst), "the sessions were free between the check and the write");
        assert_eq!(sent_to_program(&input), "\r");
    }

    // ---- The radar's Interrupt and Hold (docs/plans/2026-11-27-collision-radar.md, Task 6) ----

    /// X8: Esc, exactly one byte, into a settled Working tab; nothing into Idle, Needs you, a state
    /// still settling, a shell, or an unknown session.
    #[test]
    fn interrupt_writes_one_esc_into_a_working_tab_and_nothing_else_anywhere() {
        use kaava_ipc::ReceiptReason as R;
        let (m, input, t0) = claude_tab(LinkState::Linked);
        assert_eq!(m.interrupt(1), Verdict::Skip(R::NotWorking), "idle");
        settle(&m, WAITING, t0 + Duration::from_secs(1));
        assert_eq!(m.interrupt(1), Verdict::Skip(R::NeedsYou));
        deliver_at(&m.sessions, 1, BUSY.as_bytes(), t0 + Duration::from_secs(2));
        assert_eq!(m.interrupt(1), Verdict::Skip(R::Settling), "Working not settled yet");
        assert_eq!(sent_to_program(&input), "", "Esc typed into a state that isn't settled Working");
        fire_signals(&m.sessions, &[1], t0 + Duration::from_secs(2) + crate::signals::HOLD);
        assert_eq!(m.interrupt(1), Verdict::Type);
        assert_eq!(sent_to_program(&input), "\x1b", "not exactly one Esc");
        assert_eq!(m.interrupt(9), Verdict::Skip(R::NoSession));
        m.sessions.lock().unwrap().get_mut(&1).unwrap().info.program = Program::Shell;
        assert_eq!(m.interrupt(1), Verdict::Skip(R::NotClaude));
        assert_eq!(sent_to_program(&input), "");
    }

    /// C1's race for Interrupt: the Working check and the Esc are one hold of the lock, so a
    /// permission dialog drawn between them can't get in (and so can't be answered by the Esc).
    #[test]
    fn interrupt_checks_and_writes_in_one_hold_of_the_lock() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        settle(&m, BUSY, t0 + Duration::from_secs(1));
        let flipped = Arc::new(AtomicBool::new(false));
        let f = Arc::clone(&flipped);
        *m.between.lock().unwrap() = Some(Box::new(move |sessions: &Sessions| {
            if let Ok(mut map) = sessions.try_lock() {
                let s = map.get_mut(&1).unwrap();
                s.deliver(Chunk::new(1, WAITING.as_bytes()), t0 + Duration::from_secs(2));
                s.pump_signals(t0 + Duration::from_secs(3));
                f.store(true, Ordering::SeqCst);
            }
        }));
        assert_eq!(m.interrupt(1), Verdict::Type);
        assert!(!flipped.load(Ordering::SeqCst), "the state changed between the check and the Esc");
        assert_eq!(sent_to_program(&input), "\x1b");
    }

    /// Hold: a message to a held tab waits (`on_hold`) even at its idle prompt, and Send now keeps
    /// it waiting; Release types it at once, exactly once. Interrupt is not held.
    #[test]
    fn a_held_tab_gets_no_message_until_released() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let b = Arc::new(Backlog::new(1 << 20, 1));
        m.set_hold(1, true).unwrap();
        assert!(m.is_held(1) && m.list()[0].held == Some(true));
        m.compose("now", &[1], "hi", false, &b).unwrap();
        m.compose("m1", &[1], "hi", true, &b).unwrap();
        m.send_held("m1", 1);
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(1));
        assert_eq!(sent_to_program(&input), "", "typed into a held tab");
        settle(&m, BUSY, t0 + Duration::from_secs(2));
        assert_eq!(m.interrupt(1), Verdict::Type, "Interrupt is the user's own click, not a message");
        assert_eq!(sent_to_program(&input), "\x1b");
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(3));
        assert_eq!(sent_to_program(&input), "", "typed into a held tab at its settled Idle");
        m.set_hold(1, false).unwrap();
        assert_eq!(sent_to_program(&input), PASTE_HI);
        assert!(!m.is_held(1) && m.list()[0].held.is_none());
        settle(&m, BUSY, t0 + Duration::from_secs(4));
        settle(&m, AT_PROMPT, t0 + Duration::from_secs(5));
        assert_eq!(sent_to_program(&input), "", "typed twice");
        assert_eq!(receipts(&b), ["now 1 skipped on_hold", "m1 1 held on_hold", "m1 1 sent"]);
        assert!(m.set_hold(9, true).unwrap_err().to_string().contains("no session 9"));
    }

    /// Hold is Kaava's only: the program's output still reaches its attachments, and the user's own
    /// keys still reach the program.
    #[test]
    fn hold_never_blocks_the_agents_output_or_the_users_keys() {
        let (m, input, t0) = claude_tab(LinkState::Linked);
        let mut att = m.attach(1).unwrap();
        m.set_hold(1, true).unwrap();
        deliver_at(&m.sessions, 1, b"agent output", t0 + Duration::from_secs(1));
        assert_eq!(drain(&mut att.events), vec![out(1, "agent output")], "the agent's output was held");
        // (The user's own keys under Hold are checked live, in tests/radar_actions_e2e.rs: this
        // harness has no writer thread for them.)
        assert_eq!(sent_to_program(&input), "");
    }
}
