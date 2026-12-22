//! A connection's output queue: everything the server will send one client, per attachment, with
//! the bound that keeps a slow client from costing unbounded memory.
//!
//! # What is queued
//!
//! Each attachment of a session to the connection is a [`Lane`]: its `Attached`, its replay, its
//! live output and its `Exited`, in that order. Sessions write their output into their lanes
//! directly (no task in between), and the connection's writer takes it out ([`Backlog::next`]).
//! Control messages that belong to no attachment (`Spawned`, `Sessions`, `Error`) have a queue of
//! their own.
//!
//! # Order and priority
//!
//! Within a lane, order is kept, and consecutive output is merged into one frame of at most
//! [`MAX_FRAME_BYTES`] (a chunk that is not merged goes out as the frame it already is, with no
//! copy). Across lanes, the writer takes the *primary* session first: the one the client says it
//! shows ([`Backlog::set_focus`]), else the one it last sent input to ([`Backlog::note_input`]).
//! Everything else, control messages included, goes in the order it was queued, and the primary's
//! output never goes ahead of a control message queued before it. Nothing a client does depends
//! on the order of two sessions' output, so a keystroke echo never waits behind other sessions'
//! backlog; it waits at most for one [`WRITE_BATCH`] already being written, plus what the socket
//! holds. A control message (`Spawned`, `Sessions`, `Error`) waits at most for what was queued
//! before it, however busy the primary session is, and never makes the primary wait for other
//! lanes' older output; with no primary output waiting, a client can use a reply as a marker after
//! the output of what it asked for earlier.
//!
//! # The bound: fair overrun
//!
//! Every queued byte (live output and replays, from when it is queued until the writer has
//! written it) is counted, and live output may not take the live part of that count past the
//! connection's cap. Replays are not held to it: each is what the client asked for (or a resync),
//! at most one scrollback per attachment, and dropping one only means sending it again. Live output
//! that would pass the cap is queued only after the lanes *responsible* are overrun: each time the
//! one holding the largest share of the queued live output, where the primary session's share
//! (and the input session's, if the client names a focus) counts [`PROTECTED_WEIGHT`] times less.
//! That may be the arriving output's own lane, and it is then dropped.
//!
//! Live output of a session other than the primary that has waited longer than [`MAX_QUEUE_AGE`]
//! also overruns the lane holding the most live output, other than the primary's (if it holds at
//! least [`AGE_OVERRUN_MIN`]): the byte cap bounds memory, the age bounds how far behind the
//! client falls on what it does not show. The primary session is spared: it is sent first, so its
//! own backlog holds up only itself, and overrunning it would swap that backlog for a replay of
//! its whole scrollback (usually more), behind which its output would soon be too old again, and
//! so on (the tab would never stream). It is left to the cap.
//!
//! Quiet sessions hold little live output, so they are overrun last, however big their replay.
//! An overrun lane is marked stale, everything it has queued is dropped at once (so the bytes are
//! freed even while the socket is blocked), and it is reported to the connection, which resyncs it
//! later. A session never waits on a backlog.
//!
//! # Hidden lanes linger
//!
//! A lane that streams a tab the client does not show ([`Lane::set_lingers`]: a hidden attachment
//! of a light session, see [`crate::session`]) holds its output up to [`HIDDEN_LINGER`] before the
//! writer takes it, so that a tab redrawing a status line many times a second costs the client a
//! few merged messages a second, not one per redraw: what a hidden tab costs the UI is mostly
//! per message, not per byte. Output with a query the supervisor recognizes in it (its replies,
//! [`Chunk::replies`]: DA1, which apps send last as a sentinel after their other startup queries,
//! kitty's, DECRQM), a control message (`Exited`, `Kitty`) or a catch-up behind it goes at once,
//! with everything before it. The primary session never lingers, nor does anything once the
//! connection is finishing.
//!
//! # What was written
//!
//! Each lane knows the stream offset of the last output the writer took from it (its position,
//! [`Backlog::close`]): what the client's terminal has, or will have once the bytes in flight
//! arrive. Output dropped before it was taken (an overrun, a close, a dropped connection) never
//! reaches the client, so the client cannot answer the queries in it: the lane collects their
//! replies ([`Chunk::replies`]) and the session sends them to the program ([`Lane`]).
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use kaava_ipc::{ServerMsg, SessionId, SessionInfo};
use tokio::sync::{Notify, mpsc::UnboundedSender};
use tokio_tungstenite::tungstenite::Message;

use crate::session::{Chunk, Event, FRAME_HEADER};

/// Upper bound for one merged output frame (keeps a single frame from monopolising the socket).
pub const MAX_FRAME_BYTES: usize = 64 * 1024;
/// About how many output bytes the writer takes for one write (at least one item). Bounds how long
/// newly queued output of the primary session waits behind a write already under way.
pub const WRITE_BATCH: usize = 64 * 1024;
/// How many times less a protected session's share counts when choosing whom to overrun.
pub const PROTECTED_WEIGHT: usize = 8;
/// Output may wait in the queue this long. Past it, the lane holding the most (if that is at
/// least [`AGE_OVERRUN_MIN`]) is overrun, so a client that has fallen behind catches up in about
/// this time rather than only once the byte cap is reached.
pub const MAX_QUEUE_AGE: Duration = Duration::from_millis(500);
/// A lane holding less than this is never overrun for age: it is not what holds the client up.
pub const AGE_OVERRUN_MIN: usize = 64 * 1024;
/// How long a lingering (hidden) lane's output may wait to be merged with what follows (see the
/// module docs). Well under [`MAX_QUEUE_AGE`]. A claude-like tab redraws about 12 times a second:
/// this makes it 4 messages a second.
pub const HIDDEN_LINGER: Duration = Duration::from_millis(250);

/// One attachment of a session to one connection. Set stale when it is overrun or let go of;
/// nothing more is queued for it then, and what it had queued is gone. The replies to the queries
/// in the output it dropped unwritten wait here until the session sends them to the program
/// (when it next finds the lane stale, or when the lane is detached), exactly once.
#[derive(Debug)]
pub struct Lane {
    id: u64,
    session: SessionId,
    stale: AtomicBool,
    unanswered: Mutex<Vec<u8>>,
    /// Once it is removed from its backlog: the stream offset the writer had taken it to.
    left_at: Mutex<Option<u64>>,
    /// It streams a tab the client does not show: its output lingers (see the module docs).
    lingers: AtomicBool,
}

impl Lane {
    pub fn new(id: u64, session: SessionId) -> Arc<Self> {
        Arc::new(Self {
            id,
            session,
            stale: AtomicBool::new(false),
            unanswered: Mutex::default(),
            left_at: Mutex::default(),
            lingers: AtomicBool::new(false),
        })
    }

    /// Whether its output lingers before it is sent (see the module docs): it streams a tab the
    /// client does not show.
    pub fn set_lingers(&self, lingers: bool) {
        self.lingers.store(lingers, Ordering::SeqCst);
    }

    pub fn lingers(&self) -> bool {
        self.lingers.load(Ordering::SeqCst)
    }

    /// Once the lane has been removed from its backlog (overrun or closed): the stream offset the
    /// writer had taken its output up to, the client's terminal position (see `Queue::position`).
    /// `None` while it is open, or if that is unknown (its replay was never taken).
    pub fn position(&self) -> Option<u64> {
        *self.left_at.lock().unwrap()
    }

    /// The replies owed for output this lane dropped unwritten; each is taken once.
    pub(crate) fn take_unanswered(&self) -> Vec<u8> {
        std::mem::take(&mut *self.unanswered.lock().unwrap())
    }

    fn owe(&self, items: &VecDeque<(u64, Instant, Item)>) {
        let mut owed = self.unanswered.lock().unwrap();
        for (_, _, item) in items {
            if let Item::Output(c) = item {
                owed.extend_from_slice(c.replies());
            }
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn is_stale(&self) -> bool {
        self.stale.load(Ordering::SeqCst)
    }

    fn set_stale(&self) {
        self.stale.store(true, Ordering::SeqCst);
    }
}

#[derive(Debug)]
enum Item {
    Output(Chunk),
    /// A whole output frame, and the stream offset just past it.
    Replay(Vec<u8>, u64),
    Msg(ServerMsg),
}

impl Item {
    /// Its output bytes (replay or live).
    fn bytes(&self) -> usize {
        match self {
            Item::Output(c) => c.len(),
            Item::Replay(f, _) => f.len() - FRAME_HEADER,
            Item::Msg(_) => 0,
        }
    }

    /// The part of [`Self::bytes`] that is a replay.
    fn replay(&self) -> usize {
        if matches!(self, Item::Replay(..)) { self.bytes() } else { 0 }
    }
}

struct Queue {
    lane: Arc<Lane>,
    /// With the sequence number each was queued with (across the connection's lanes) and when.
    items: VecDeque<(u64, Instant, Item)>,
    /// The output bytes in `items`.
    queued: usize,
    /// The part of `queued` that is a replay.
    replay: usize,
    /// The stream offset the writer has taken the lane's output up to: where the client's
    /// terminal is once what is in flight arrives. `None` until its replay is taken (the client
    /// may not have reset its terminal yet), unless it is a catch-up.
    position: Option<u64>,
}

impl Queue {
    /// The live output it holds: what it is overrun by.
    fn live(&self) -> usize {
        self.queued - self.replay
    }

    /// Until when its front item lingers (`None`: it may go now): see the module docs.
    fn lingers_until(&self, linger: Duration) -> Option<Instant> {
        if linger.is_zero() || !self.lane.lingers() {
            return None;
        }
        let (_, at, Item::Output(_)) = self.items.front()? else { return None };
        // A query the supervisor knows, a control message or a catch-up behind it: at once.
        let urgent = self.items.iter().any(|(_, _, item)| !matches!(item, Item::Output(c) if c.replies().is_empty()));
        (!urgent).then(|| *at + linger)
    }

    /// The next message: its front item, with the output queued right behind it merged in (the
    /// flag: whether anything was).
    fn pop_message(&mut self, max_frame: usize) -> (Message, Taken, bool) {
        let (_, _, first) = self.items.pop_front().expect("pop from an empty lane");
        let mut merged = false;
        let (msg, n, replay) = match first {
            Item::Msg(m) => (text(&m), 0, 0),
            Item::Replay(frame, end) => {
                let n = frame.len() - FRAME_HEADER;
                self.position = Some(end);
                (Message::Binary(frame.into()), n, n)
            }
            Item::Output(first) => {
                let mut run = vec![first];
                let mut len = run[0].len();
                while let Some((_, _, Item::Output(next))) = self.items.front()
                    && len + next.len() <= max_frame
                {
                    len += next.len();
                    let Some((_, _, Item::Output(next))) = self.items.pop_front() else { unreachable!() };
                    run.push(next);
                }
                self.position = run.last().map(Chunk::end);
                let msg = if let [only] = &run[..] {
                    Message::Binary(only.frame())
                } else {
                    merged = true;
                    let mut frame = Vec::with_capacity(FRAME_HEADER + len);
                    frame.extend_from_slice(&self.lane.session.to_le_bytes());
                    for c in &run {
                        frame.extend_from_slice(c);
                    }
                    Message::Binary(frame.into())
                };
                (msg, len, 0)
            }
        };
        self.queued -= n;
        self.replay -= replay;
        (msg, Taken { bytes: n, replay }, merged)
    }
}

fn text(m: &ServerMsg) -> Message {
    Message::Text(serde_json::to_string(m).expect("ServerMsg serializes").into())
}

#[derive(Default)]
struct State {
    /// Bytes in the lanes plus bytes the writer has taken and not yet released.
    queued: usize,
    /// The part of `queued` that is live output (not a replay): what the cap bounds.
    live: usize,
    peak: usize,
    overruns: usize,
    /// Frames the writer merged from more than one chunk.
    merged: usize,
    /// How long lingering lanes' output may wait (see the module docs).
    linger: Duration,
    lanes: HashMap<u64, Queue>,
    /// With their sequence numbers: they keep their place among the lanes' output.
    control: VecDeque<(u64, ServerMsg)>,
    seq: u64,
    focus: Option<SessionId>,
    input: Option<SessionId>,
    /// No more is queued; the writer sends what is left and stops.
    finished: bool,
}

impl State {
    fn push_control(&mut self, msg: ServerMsg) {
        self.seq += 1;
        let seq = self.seq;
        self.control.push_back((seq, msg));
    }

    fn push(&mut self, lane: u64, item: Item, now: Instant) {
        self.seq += 1;
        let (n, replay) = (item.bytes(), item.replay());
        let q = self.lanes.get_mut(&lane).expect("push to an open lane");
        q.items.push_back((self.seq, now, item));
        q.queued += n;
        q.replay += replay;
        self.queued += n;
        self.live += n - replay;
        self.peak = self.peak.max(self.queued);
    }

    fn primary(&self) -> Option<SessionId> {
        self.focus.or(self.input)
    }

    fn protected(&self, session: SessionId) -> bool {
        Some(session) == self.focus || Some(session) == self.input
    }

    /// The lane to overrun next: the largest weighted share of the live output the lanes hold,
    /// among those holding at least `min` bytes of it, leaving out session `spare`'s.
    fn victim(&self, min: usize, spare: Option<SessionId>) -> Option<u64> {
        self.lanes
            .values()
            .filter(|q| Some(q.lane.session) != spare && q.live() > 0 && q.live() >= min)
            .max_by_key(|q| if self.protected(q.lane.session) { q.live() / PROTECTED_WEIGHT } else { q.live() })
            .map(|q| q.lane.id)
    }

    /// When the longest-waiting live output still queued, other than session `spare`'s, was
    /// queued.
    fn oldest(&self, spare: Option<SessionId>) -> Option<Instant> {
        self.lanes
            .values()
            .filter(|q| Some(q.lane.session) != spare)
            // Behind at most its `Attached` and replay.
            .filter_map(|q| q.items.iter().find(|(_, _, item)| matches!(item, Item::Output(_))).map(|(_, at, _)| *at))
            .min()
    }

    /// Removes a lane and everything it holds (which now owes its replies); marks it stale.
    /// Returns it with its position.
    fn remove(&mut self, lane: u64) -> Option<(Arc<Lane>, Option<u64>)> {
        let q = self.lanes.remove(&lane)?;
        q.lane.set_stale();
        q.lane.owe(&q.items);
        *q.lane.left_at.lock().unwrap() = q.position;
        self.queued -= q.queued;
        self.live -= q.live();
        Some((q.lane, q.position))
    }

    /// `taken` has been written (or the write failed).
    fn release(&mut self, taken: Taken) {
        debug_assert!(self.queued >= taken.bytes && self.live >= taken.bytes - taken.replay, "released {taken:?} of {} queued", self.queued);
        self.queued -= taken.bytes;
        self.live -= taken.bytes - taken.replay;
    }

    fn is_empty(&self) -> bool {
        self.control.is_empty() && self.lanes.values().all(|q| q.items.is_empty())
    }

    /// How long output may linger now: not at all once the connection is finishing.
    fn linger(&self) -> Duration {
        if self.finished { Duration::ZERO } else { self.linger }
    }

    /// When the first lingering output may go.
    fn next_due(&self) -> Option<Instant> {
        let linger = self.linger();
        self.lanes.values().filter_map(|q| q.lingers_until(linger)).min()
    }
}

/// What the writer sends next, and the output bytes in it (to [`Backlog::release`] once written).
#[derive(Debug)]
pub struct Batch {
    pub messages: Vec<Message>,
    pub taken: Taken,
}

/// Output bytes the writer has taken: they stay counted until [`Backlog::release`]d.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Taken {
    /// Every output byte (replay and live).
    pub bytes: usize,
    /// The part of `bytes` that is a replay.
    pub replay: usize,
}

/// See the module docs.
pub struct Backlog {
    cap: usize,
    low_water: usize,
    max_age: Duration,
    state: Mutex<State>,
    /// Something to send, or finished.
    ready: Notify,
    drained: Notify,
    reports: Option<UnboundedSender<Arc<Lane>>>,
    /// The client said it reads the change-request plan ([`kaava_ipc::ClientMsg::ClientFeatures`]
    /// with [`kaava_ipc::FEATURE_COS_CHANGES`]); until then `plan` and `plan_version` go out as an
    /// older supervisor sent them ([`crate::build_plan::msg_for_older_client`]).
    plan_changes: AtomicBool,
}

impl Backlog {
    /// `cap`: most live output bytes queued; `low_water`: see [`Self::below_low_water`].
    pub fn new(cap: usize, low_water: usize) -> Self {
        Self { cap, low_water, max_age: MAX_QUEUE_AGE, state: Mutex::default(), ready: Notify::new(), drained: Notify::new(), reports: None, plan_changes: AtomicBool::new(false) }
    }

    /// With output allowed to wait `max_age` instead of [`MAX_QUEUE_AGE`].
    pub fn max_age(self, max_age: Duration) -> Self {
        Self { max_age, ..self }
    }

    /// With lingering lanes' output held up to `linger` (none by default; the server uses
    /// [`HIDDEN_LINGER`]).
    pub fn linger(self, linger: Duration) -> Self {
        self.state.lock().unwrap().linger = linger;
        self
    }

    /// As [`Self::new`]; every lane it overruns is sent to `reports`.
    pub fn with_reports(cap: usize, low_water: usize, reports: UnboundedSender<Arc<Lane>>) -> Self {
        Self { reports: Some(reports), ..Self::new(cap, low_water) }
    }

    /// Every output byte queued or being written, replays included.
    pub fn queued(&self) -> usize {
        self.state.lock().unwrap().queued
    }

    /// The most that was ever queued at once.
    pub fn peak(&self) -> usize {
        self.state.lock().unwrap().peak
    }

    /// How many times a lane has been overrun.
    pub fn overruns(&self) -> usize {
        self.state.lock().unwrap().overruns
    }

    /// How many frames the writer has merged from more than one chunk (tests: that merging ran).
    pub fn merged_frames(&self) -> usize {
        self.state.lock().unwrap().merged
    }

    /// The output bytes `lane` holds (0 once it is gone).
    pub fn queued_for(&self, lane: &Lane) -> usize {
        self.state.lock().unwrap().lanes.get(&lane.id).map_or(0, |q| q.queued)
    }

    /// Takes every live output chunk still queued, in no particular order (their counts stay).
    #[cfg(test)]
    pub(crate) fn take_chunks(&self) -> Vec<Chunk> {
        let mut st = self.state.lock().unwrap();
        let items = st.lanes.values_mut().flat_map(|q| std::mem::take(&mut q.items));
        items.filter_map(|(_, _, item)| if let Item::Output(c) = item { Some(c) } else { None }).collect()
    }

    /// Takes every control message still queued in lanes, as JSON text, in no particular order.
    #[cfg(test)]
    pub(crate) fn take_messages(&self) -> Vec<String> {
        let mut st = self.state.lock().unwrap();
        let items = st.lanes.values_mut().flat_map(|q| std::mem::take(&mut q.items));
        items.filter_map(|(_, _, item)| if let Item::Msg(m) = item { Some(serde_json::to_string(&m).unwrap()) } else { None }).collect()
    }

    /// Takes one batch as the writer does (at most about `budget` output bytes, in frames of at
    /// most `budget`), releases it as written, and returns it: frames as `session:payload`, control
    /// messages as their JSON.
    #[cfg(test)]
    pub(crate) fn write(&self, budget: usize) -> Vec<String> {
        let mut st = self.state.lock().unwrap();
        let Some(batch) = take(&mut st, budget, budget) else { return Vec::new() };
        drop(st);
        self.release(batch.taken);
        batch
            .messages
            .into_iter()
            .map(|m| match m {
                Message::Binary(b) => {
                    let (id, data) = kaava_ipc::decode_output(&b).expect("an output frame");
                    format!("{id}:{}", String::from_utf8_lossy(data))
                }
                Message::Text(t) => t.as_str().to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    /// Takes every control message queued outside lanes, as JSON text, in order.
    #[cfg(test)]
    pub(crate) fn take_control(&self) -> Vec<String> {
        let mut st = self.state.lock().unwrap();
        std::mem::take(&mut st.control).into_iter().map(|(_, m)| serde_json::to_string(&m).unwrap()).collect()
    }

    /// The session the client shows (`None`: none).
    pub fn set_focus(&self, session: Option<SessionId>) {
        self.state.lock().unwrap().focus = session;
    }

    /// The client has just sent input to `session`.
    pub fn note_input(&self, session: SessionId) {
        self.state.lock().unwrap().input = Some(session);
    }

    /// The session whose output goes first: the focus, else the one that last had input.
    pub fn primary(&self) -> Option<SessionId> {
        self.state.lock().unwrap().primary()
    }

    /// The session the client says it shows, if it has said.
    pub fn focus(&self) -> Option<SessionId> {
        self.state.lock().unwrap().focus
    }

    /// Whether the client says which session it shows (so any other is hidden).
    pub fn focus_known(&self) -> bool {
        self.state.lock().unwrap().focus.is_some()
    }

    /// From now on, the client reads the change-request plan (see [`Self::reads_plan_changes`]).
    pub fn set_plan_changes(&self, on: bool) {
        self.plan_changes.store(on, Ordering::Relaxed);
    }

    /// Whether the client said it reads the change-request plan's states and fields.
    pub fn reads_plan_changes(&self) -> bool {
        self.plan_changes.load(Ordering::Relaxed)
    }

    /// A `plan` or `plan_version` as this client reads it (see the field's docs).
    fn for_client(&self, msg: ServerMsg) -> ServerMsg {
        match msg {
            m @ (ServerMsg::Plan { .. } | ServerMsg::PlanVersion { .. }) if !self.reads_plan_changes() => crate::build_plan::msg_for_older_client(m),
            m => m,
        }
    }

    /// A control message that belongs to no attachment. False once the connection is finished.
    pub fn send(&self, msg: ServerMsg) -> bool {
        let msg = self.for_client(msg);
        let mut st = self.state.lock().unwrap();
        if st.finished {
            return false;
        }
        st.push_control(msg);
        drop(st);
        self.ready.notify_one();
        true
    }

    /// As [`Self::send`], but in the place of a control message still queued that `same` matches,
    /// if there is one: a newer picture of one thing (a Peek frame) never waits behind an older
    /// one, and a client that reads slowly holds one at most.
    pub fn send_replacing(&self, msg: ServerMsg, same: impl Fn(&ServerMsg) -> bool) -> bool {
        let msg = self.for_client(msg);
        let mut st = self.state.lock().unwrap();
        if st.finished {
            return false;
        }
        if let Some((_, queued)) = st.control.iter_mut().find(|(_, m)| same(m)) {
            *queued = msg;
            return true;
        }
        st.push_control(msg);
        drop(st);
        self.ready.notify_one();
        true
    }

    /// [`Self::open_at`] a replay that ends at stream offset 0 (tests that track no offsets).
    #[cfg(test)]
    pub(crate) fn open(&self, lane: &Arc<Lane>, info: SessionInfo, kitty_flags: u8, replay_frame: Vec<u8>) {
        self.open_at(lane, info, kitty_flags, replay_frame, 0, None, None);
    }

    /// Opens `lane` with what an attachment starts with: `Attached`, the replay frame (counted
    /// whatever the cap: the client asked for it, or is being resynced) and, for a session that
    /// has ended, `Exited`. `end`: the stream offset just past the frame's last byte.
    /// `catch_up`: `Some(from)` when the frame holds only the output since offset `from`, where
    /// the client's terminal already is (`Attached` says so, and the lane's position starts there).
    /// `size`: the frame is a screen snapshot taken at that size (`Attached::cols` / `rows`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_at(&self, lane: &Arc<Lane>, info: SessionInfo, kitty_flags: u8, frame: Vec<u8>, end: u64, catch_up: Option<u64>, size: Option<(u16, u16)>) {
        let mut st = self.state.lock().unwrap();
        if st.finished {
            lane.set_stale();
            return;
        }
        let (alive, exit_code, now) = (info.alive, info.exit_code, Instant::now());
        let queue = Queue { lane: Arc::clone(lane), items: VecDeque::new(), queued: 0, replay: 0, position: catch_up };
        st.lanes.insert(lane.id, queue);
        st.push(lane.id, Item::Msg(ServerMsg::Attached { session: info, kitty_flags, catch_up: catch_up.is_some(), cols: size.map(|s| s.0), rows: size.map(|s| s.1) }), now);
        st.push(lane.id, Item::Replay(frame, end), now);
        if !alive {
            // An attach after the end: the session list says nothing of who ended it.
            st.push(lane.id, Item::Msg(ServerMsg::Exited { session_id: lane.session, exit_code, killed: false }), now);
        }
        drop(st);
        self.ready.notify_one();
    }

    /// Queues, in `lane`, an `Attached` with `catch_up` and an empty frame that ends at stream
    /// offset `end`: the answer to a `resume` of an attachment that streamed while hidden, whose
    /// lane already holds everything up to `end`. False if `lane` is stale or gone.
    pub(crate) fn caught_up(&self, lane: &Lane, info: SessionInfo, kitty_flags: u8, end: u64) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.finished || !st.lanes.contains_key(&lane.id) {
            return false;
        }
        let now = Instant::now();
        st.push(lane.id, Item::Msg(ServerMsg::Attached { session: info, kitty_flags, catch_up: true, cols: None, rows: None }), now);
        st.push(lane.id, Item::Replay(lane.session.to_le_bytes().to_vec(), end), now);
        drop(st);
        self.ready.notify_one();
        true
    }

    /// Queues a session's event in `lane`, overrunning the lanes responsible if it would not fit
    /// or the queue has fallen too far behind (see the module docs). False if `lane` is (now)
    /// stale or gone: its stream ends.
    pub(crate) fn push(&self, lane: &Lane, ev: &Event) -> bool {
        self.push_at(lane, ev, Instant::now())
    }

    fn push_at(&self, lane: &Lane, ev: &Event, now: Instant) -> bool {
        let (item, n) = match ev {
            Event::Output(_, c) => (Item::Output(c.clone()), c.len()),
            Event::Exited(session_id, exit_code, killed) => (Item::Msg(ServerMsg::Exited { session_id: *session_id, exit_code: *exit_code, killed: *killed }), 0),
            Event::Sized(session_id, cols, rows, phone) => (Item::Msg(ServerMsg::Sized { session_id: *session_id, cols: *cols, rows: *rows, phone: *phone }), 0),
            Event::Kitty(session_id, flags) => (Item::Msg(ServerMsg::Kitty { session_id: *session_id, flags: *flags }), 0),
        };
        let mut overrun = Vec::new();
        let (accepted, before, after) = {
            let mut st = self.state.lock().unwrap();
            let before = st.queued;
            // Fallen too far behind on a session it does not show: whoever holds the most live
            // output goes, if that is a real share. Never the primary session (module docs).
            let primary = st.primary();
            if n > 0
                && st.oldest(primary).is_some_and(|at| now.saturating_duration_since(at) > self.max_age)
                && let Some(victim) = st.victim(AGE_OVERRUN_MIN, primary)
            {
                st.overruns += 1;
                overrun.extend(st.remove(victim).map(|(lane, _)| lane));
            }
            let accepted = loop {
                if st.finished || !st.lanes.contains_key(&lane.id) {
                    break false;
                }
                if n == 0 || st.live + n <= self.cap {
                    st.push(lane.id, item, now);
                    break true;
                }
                // If dropping all the live output still queued would not make room (the rest is
                // being written, or the chunk alone is too big), dropping others helps no one:
                // the arriving lane goes.
                let droppable: usize = st.lanes.values().map(Queue::live).sum();
                let victim = if st.live - droppable + n > self.cap { lane.id } else { st.victim(0, None).unwrap_or(lane.id) };
                st.overruns += 1;
                overrun.extend(st.remove(victim).map(|(lane, _)| lane));
            };
            (accepted, before, st.queued)
        };
        if let Some(reports) = &self.reports {
            for lane in overrun {
                let _ = reports.send(lane);
            }
        }
        if accepted {
            self.ready.notify_one();
        }
        self.crossed(before, after);
        accepted
    }

    /// The connection lets go of `lane`: it is stale and what it holds is dropped (its replies
    /// are owed, see [`Lane`]). Not an overrun. Returns the stream offset the client has been
    /// written the lane's output up to, if known (see `Queue::position`); `None` too for a lane
    /// already gone.
    pub fn close(&self, lane: &Lane) -> Option<u64> {
        lane.set_stale();
        let (before, after, position) = {
            let mut st = self.state.lock().unwrap();
            let before = st.queued;
            let position = st.remove(lane.id).and_then(|(_, position)| position);
            (before, st.queued, position)
        };
        self.crossed(before, after);
        position
    }

    /// Whether nothing more is queued: [`Self::finish`]ed, or the socket is gone.
    pub fn is_finished(&self) -> bool {
        self.state.lock().unwrap().finished
    }

    /// Nothing more is queued; the writer sends what is left, then [`Self::next`] returns `None`.
    pub fn finish(&self) {
        self.state.lock().unwrap().finished = true;
        self.ready.notify_one();
    }

    /// The socket is gone: drop everything, queue nothing more.
    pub fn abandon(&self) {
        let mut st = self.state.lock().unwrap();
        st.finished = true;
        st.control.clear();
        for q in st.lanes.values() {
            q.lane.set_stale();
            q.lane.owe(&q.items);
        }
        st.lanes.clear();
        (st.queued, st.live) = (0, 0);
    }

    /// The next messages to send, in order, as soon as there are any: the primary session's
    /// output (but not ahead of an older control message), then everything else in the order it
    /// was queued, up to about
    /// [`WRITE_BATCH`] output bytes. `None` once finished and empty. Never waits while something
    /// is queued.
    pub async fn next(&self) -> Option<Batch> {
        loop {
            let ready = self.ready.notified();
            tokio::pin!(ready);
            ready.as_mut().enable();
            let due = {
                let mut st = self.state.lock().unwrap();
                if let Some(b) = take(&mut st, WRITE_BATCH, MAX_FRAME_BYTES) {
                    return Some(b);
                }
                if st.finished {
                    return None;
                }
                st.next_due()
            };
            match due {
                // Only lingering output is queued: wake when the first of it is due.
                Some(at) => {
                    tokio::select! {
                        () = &mut ready => {}
                        () = tokio::time::sleep_until(tokio::time::Instant::from_std(at)) => {}
                    }
                }
                None => ready.await,
            }
        }
    }

    /// A [`Batch`]'s output bytes have been written (or the write failed).
    pub fn release(&self, taken: Taken) {
        if taken.bytes == 0 {
            return;
        }
        let (before, after) = {
            let mut st = self.state.lock().unwrap();
            let before = st.queued;
            st.release(taken);
            (before, st.queued)
        };
        self.crossed(before, after);
    }

    fn crossed(&self, before: usize, after: usize) {
        if before >= self.low_water && after < self.low_water {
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

/// Takes the next batch (see [`Backlog::next`]); its bytes stay counted until released. `None`:
/// nothing is queued, or only output that lingers.
fn take(st: &mut State, budget: usize, max_frame: usize) -> Option<Batch> {
    take_at(st, budget, max_frame, Instant::now())
}

fn take_at(st: &mut State, budget: usize, max_frame: usize, now: Instant) -> Option<Batch> {
    if st.is_empty() {
        return None;
    }
    let mut messages = Vec::new();
    let mut taken = Taken::default();
    let primary = st.primary();
    let linger = st.linger();
    while taken.bytes < budget {
        // The oldest next item of the primary's lane, or of the others (but not output that
        // lingers); `None` is a control message.
        let oldest = |of_primary: bool| {
            st.lanes
                .values()
                .filter(|q| (Some(q.lane.session) == primary) == of_primary)
                .filter(|q| of_primary || q.lingers_until(linger).is_none_or(|due| due <= now))
                .filter_map(|q| q.items.front().map(|(seq, _, _)| (*seq, Some(q.lane.id))))
                .min()
        };
        let control = st.control.front().map(|(seq, _)| (*seq, None));
        // The primary first, unless a control message was queued before its next item: then
        // that message (not other lanes' older output, which the primary does not wait for).
        let next = match (oldest(true), control) {
            (Some(p), Some(c)) if c < p => Some(c),
            (Some(p), _) => Some(p),
            (None, _) => [oldest(false), control].into_iter().flatten().min(),
        };
        match next {
            None => break,
            Some((_, None)) => {
                let (_, m) = st.control.pop_front().expect("picked");
                messages.push(text(&m));
            }
            Some((_, Some(id))) => {
                let (m, t, merged) = st.lanes.get_mut(&id).expect("picked from the map").pop_message(max_frame);
                st.merged += usize::from(merged);
                messages.push(m);
                taken.bytes += t.bytes;
                taken.replay += t.replay;
            }
        }
    }
    (!messages.is_empty()).then_some(Batch { messages, taken })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaava_ipc::{Program, decode_output, encode_output};
    use tokio::sync::mpsc::{error::TryRecvError, unbounded_channel};

    fn info(id: SessionId, alive: bool) -> SessionInfo {
        SessionInfo { session_id: id, title: format!("S{id:02} · Shell"), program: Program::Shell, alive, exit_code: (!alive).then_some(2), cwd: None, key: None, restored: None, save_screen: None, worktree: None, held: None, profile: None, started_from: None, agent: None }
    }

    /// A lane of session `id` with an empty replay, its `Attached` and replay already taken.
    fn lane(b: &Backlog, id: SessionId) -> Arc<Lane> {
        let lane = Lane::new(u64::from(id), id);
        b.open(&lane, info(id, true), 0, encode_output(id, b""));
        let mut st = b.state.lock().unwrap();
        st.lanes.get_mut(&lane.id).unwrap().items.clear();
        lane
    }

    fn out(b: &Backlog, lane: &Lane, s: &str) -> bool {
        b.push(lane, &Event::Output(lane.session, Chunk::new(lane.session, s.as_bytes())))
    }

    /// Frames as `session:payload`, control messages as their JSON.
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

    /// Everything queued, as the writer would take it, with `budget` per batch.
    fn drain(b: &Backlog, budget: usize, max_frame: usize) -> Vec<Vec<String>> {
        let mut batches = Vec::new();
        loop {
            let mut st = b.state.lock().unwrap();
            let Some(batch) = take(&mut st, budget, max_frame) else { break };
            drop(st);
            b.release(batch.taken);
            batches.push(shown(batch.messages));
        }
        batches
    }

    fn all(b: &Backlog) -> Vec<String> {
        drain(b, usize::MAX, 1024).concat()
    }

    const EXITED_3: &str = r#"{"type":"exited","session_id":3,"exit_code":2}"#;

    /// Peek's frames (the Spy plan, Task 6): a newer frame of a session takes the place of one
    /// still queued, so a client that reads slowly holds one per session; another session's, and
    /// every other message, queue as usual; once written, the next frame queues again.
    #[test]
    fn a_newer_peek_frame_replaces_one_still_queued() {
        let peek = |id: SessionId, cols: u16| ServerMsg::Peek { session_id: id, screen: Box::new(kaava_ipc::PeekScreen { cols, rows: 1, alt: false, cursor: None, styles: vec![], lines: vec![vec![]] }) };
        let same = |id: SessionId| move |q: &ServerMsg| matches!(q, ServerMsg::Peek { session_id, .. } if *session_id == id);
        let b = Backlog::new(1024, 1);
        assert!(b.send_replacing(peek(1, 10), same(1)));
        b.send(ServerMsg::Activity { session_id: 9 });
        assert!(b.send_replacing(peek(2, 20), same(2)));
        assert!(b.send_replacing(peek(1, 11), same(1)));
        let cols = |all: Vec<String>| all.iter().map(|m| m.split(r#""cols":"#).nth(1).map_or("-".to_owned(), |r| r[..2].to_owned())).collect::<Vec<_>>();
        assert_eq!(cols(all(&b)), ["11", "-", "20"], "1's newer frame in its place, the others kept");
        assert!(b.send_replacing(peek(1, 12), same(1)));
        assert_eq!(cols(all(&b)), ["12"], "written: the next queues");
        b.finish();
        assert!(!b.send_replacing(peek(1, 13), same(1)), "a finished connection takes none");
    }

    /// An empty scrollback still gets its replay frame (header only), so the client never has to
    /// guess whether the next frame is the replay or live output.
    #[test]
    fn an_attachment_starts_with_attached_then_the_replay_even_when_it_is_empty() {
        let b = Backlog::new(1024, 1);
        b.open(&Lane::new(1, 3), info(3, true), 0, encode_output(3, b""));
        assert_eq!(all(&b), vec![r#"{"type":"attached","session":{"session_id":3,"title":"S03 · Shell","program":"shell","alive":true,"exit_code":null},"kitty_flags":0}"#.to_string(), "3:".into()]);
    }

    #[test]
    fn an_attachment_of_an_exited_session_ends_with_its_exit() {
        let b = Backlog::new(1024, 1);
        b.open(&Lane::new(1, 3), info(3, false), 0, encode_output(3, b"bye"));
        assert_eq!(all(&b)[1..], ["3:bye".to_string(), EXITED_3.into()]);
        assert_eq!(b.queued(), 0);
    }

    /// The replay frame is not merged with the live output after it, and does not swallow or
    /// reorder it.
    #[test]
    fn the_replay_frame_stays_its_own_frame_before_live_output() {
        let b = Backlog::new(1024, 1);
        let lane = Lane::new(1, 1);
        b.open(&lane, info(1, true), 0, encode_output(1, b"history"));
        assert!(out(&b, &lane, "live"));
        assert_eq!(all(&b)[1..], ["1:history", "1:live"]);
    }

    #[test]
    fn merges_consecutive_output_and_keeps_exit_after_it() {
        let b = Backlog::new(1024, 1);
        let l = lane(&b, 1);
        for s in ["ab", "c"] {
            assert!(out(&b, &l, s));
        }
        assert!(b.push(&l, &Event::Exited(1, Some(0), false)));
        assert_eq!(all(&b), vec!["1:abc".to_string(), r#"{"type":"exited","session_id":1,"exit_code":0}"#.into()]);
    }

    #[test]
    fn respects_the_frame_size_limit_at_the_boundary() {
        for (max, want) in [(5, vec!["1:abcde"]), (4, vec!["1:abc", "1:de"])] {
            let b = Backlog::new(1024, 1);
            let l = lane(&b, 1);
            assert!(out(&b, &l, "abc") && out(&b, &l, "de"));
            assert_eq!(drain(&b, usize::MAX, max).concat(), want);
        }
        // A chunk bigger than the limit on its own still goes out whole.
        let b = Backlog::new(1024, 1);
        let l = lane(&b, 1);
        assert!(out(&b, &l, "abcdef") && out(&b, &l, "g"));
        assert_eq!(drain(&b, usize::MAX, 4).concat(), vec!["1:abcdef", "1:g"]);
    }

    #[test]
    fn never_merges_across_sessions() {
        let b = Backlog::new(1024, 1);
        let (l1, l2) = (lane(&b, 1), lane(&b, 2));
        assert!(out(&b, &l1, "a") && out(&b, &l2, "b") && out(&b, &l1, "c"));
        // Each session's output is merged in its own order; the two sessions' are never mixed.
        assert_eq!(all(&b), ["1:ac", "2:b"]);
    }

    /// A lone chunk goes out as the frame the session built: no copy.
    #[test]
    fn a_lone_chunk_is_sent_as_its_own_frame_without_a_copy() {
        let b = Backlog::new(1024, 1);
        let l = lane(&b, 1);
        let chunk = Chunk::new(1, b"k");
        assert!(b.push(&l, &Event::Output(1, chunk.clone())));
        let batch = take(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES).unwrap();
        let [Message::Binary(frame)] = &batch.messages[..] else { panic!("{:?}", batch.messages) };
        assert_eq!(frame.as_ptr(), chunk.frame().as_ptr(), "the frame was copied");
    }

    /// The primary session's output first, then everything else (control messages included) in
    /// the order it was queued.
    #[test]
    fn the_primary_session_goes_first() {
        for primary in ["focus", "input"] {
            let b = Backlog::new(1024, 1);
            let (l1, l2, l3) = (lane(&b, 1), lane(&b, 2), lane(&b, 3));
            assert!(out(&b, &l1, "a") && out(&b, &l3, "c") && out(&b, &l2, "b"));
            b.send(ServerMsg::Error { message: "x".into() });
            match primary {
                "focus" => b.set_focus(Some(2)),
                _ => b.note_input(2),
            }
            assert_eq!(all(&b), ["2:b", "1:a", "3:c", r#"{"type":"error","message":"x"}"#], "{primary}");
        }
    }

    /// A batch holds about `budget` output bytes, so newly queued primary output does not wait
    /// behind the whole backlog.
    #[test]
    fn a_batch_is_bounded_and_primary_output_queued_meanwhile_goes_next() {
        let b = Backlog::new(1 << 20, 1);
        let (l1, l2) = (lane(&b, 1), lane(&b, 2));
        for _ in 0..10 {
            assert!(out(&b, &l1, &"x".repeat(100)));
        }
        let mut st = b.state.lock().unwrap();
        let first = take(&mut st, 250, 100).unwrap();
        assert_eq!((first.messages.len(), first.taken.bytes), (3, 300));
        drop(st);
        b.note_input(2);
        assert!(out(&b, &l2, "echo"));
        let next = take(&mut b.state.lock().unwrap(), 250, 100).unwrap();
        assert_eq!(shown(next.messages)[0], "2:echo");
    }

    /// The overrun falls on the lane holding most of the backlog, not on whichever output happens
    /// to arrive when it is full; that output is queued. The overrun lane's bytes are freed at
    /// once, and it is reported.
    #[test]
    fn an_overrun_picks_the_biggest_producer_not_the_latest_arrival() {
        let (tx, mut reports) = unbounded_channel();
        let b = Backlog::with_reports(100, 10, tx);
        let (l1, l2, l3) = (lane(&b, 1), lane(&b, 2), lane(&b, 3));
        assert!(out(&b, &l1, &"a".repeat(60)) && out(&b, &l3, &"c".repeat(10)) && out(&b, &l1, &"a".repeat(20)));
        assert!(out(&b, &l2, &"b".repeat(15)), "the latest arrival was overrun");
        assert!(l1.is_stale() && !l2.is_stale() && !l3.is_stale(), "overrun: {:?}", [&l1, &l2, &l3].map(|l| l.is_stale()));
        assert_eq!(reports.try_recv().map(|l| l.session()), Ok(1));
        assert_eq!(reports.try_recv().map(|l| l.session()), Err(TryRecvError::Empty));
        assert_eq!((b.overruns(), b.queued(), b.queued_for(&l1)), (1, 25, 0), "the overrun lane's bytes were not freed");
        assert!(!out(&b, &l1, "a"), "an overrun lane takes nothing more");
        assert_eq!(all(&b), [format!("3:{}", "c".repeat(10)), format!("2:{}", "b".repeat(15))]);
    }

    /// The session the client shows, and the one it last typed into, are overrun last: only when
    /// they hold many times more than anyone else.
    #[test]
    fn protected_sessions_are_overrun_last() {
        for protect in ["focus", "input", "both"] {
            let setup = || {
                let b = Backlog::new(100, 10);
                let ls = [lane(&b, 1), lane(&b, 2), lane(&b, 3)];
                match protect {
                    "focus" => b.set_focus(Some(1)),
                    "input" => b.note_input(1),
                    _ => {
                        b.set_focus(Some(3));
                        b.note_input(1);
                    }
                }
                (b, ls)
            };
            let (b, [l1, l2, l3]) = setup();
            assert!(out(&b, &l1, &"a".repeat(60)) && out(&b, &l2, &"b".repeat(30)) && out(&b, &l3, "c"));
            assert!(out(&b, &l3, &"c".repeat(10)));
            assert!(l2.is_stale() && !l1.is_stale(), "{protect}: the protected session was overrun first");
            // When it holds far more than anyone else, it is the one responsible.
            let (b, [l1, _, l3]) = setup();
            assert!(out(&b, &l1, &"a".repeat(90)) && out(&b, &l3, "c"));
            assert!(out(&b, &l3, &"c".repeat(10)));
            assert!(l1.is_stale() && !l3.is_stale(), "{protect}");
        }
    }

    /// Output that has waited longer than the age bound overruns the lane holding the most, before
    /// the byte cap is anywhere near: the client catches up in about that time.
    #[test]
    fn output_that_waited_too_long_overruns_the_biggest_producer() {
        let b = Backlog::new(1 << 30, 10).max_age(Duration::from_millis(100));
        let (l1, l2) = (lane(&b, 1), lane(&b, 2));
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let chunk = |l: &Lane, n: usize| Event::Output(l.session, Chunk::new(l.session, &vec![b'x'; n]));
        assert!(b.push_at(&l2, &chunk(&l2, 10), t0) && b.push_at(&l1, &chunk(&l1, AGE_OVERRUN_MIN), at(1)));
        assert!(b.push_at(&l2, &chunk(&l2, 1), at(100)) && !l1.is_stale(), "overrun before the bound");
        assert!(b.push_at(&l2, &chunk(&l2, 1), at(101)), "the arriving output was dropped");
        assert!(l1.is_stale() && !l2.is_stale(), "not the biggest producer: {:?}", [&l1, &l2].map(|l| l.is_stale()));
        assert_eq!((b.overruns(), b.queued()), (1, 12));
    }

    /// A lane holding little is not what holds the client up: never overrun for age.
    #[test]
    fn a_small_lane_is_never_overrun_for_age() {
        let b = Backlog::new(1 << 30, 10).max_age(Duration::from_millis(100));
        let (l1, l2) = (lane(&b, 1), lane(&b, 2));
        let t0 = Instant::now();
        assert!(b.push_at(&l1, &Event::Output(1, Chunk::new(1, &vec![b'x'; AGE_OVERRUN_MIN - 1])), t0));
        assert!(b.push_at(&l2, &Event::Output(2, Chunk::new(2, b"y")), t0 + Duration::from_secs(5)));
        assert!(!l1.is_stale() && !l2.is_stale());
        assert_eq!(b.overruns(), 0);
    }

    /// A lone chunk bigger than the cap cannot fit whatever is dropped: its own lane goes, and
    /// nobody else is disturbed.
    #[test]
    fn a_chunk_bigger_than_the_cap_overruns_only_its_own_lane() {
        let b = Backlog::new(10, 4);
        let (l1, l2) = (lane(&b, 1), lane(&b, 2));
        assert!(out(&b, &l2, "x"));
        assert!(!out(&b, &l1, &"a".repeat(11)));
        assert!(l1.is_stale() && !l2.is_stale());
        assert_eq!((b.queued(), b.overruns()), (1, 1));
    }

    /// Bytes the writer has taken stay counted until released (they are in memory until written),
    /// but cannot be dropped: an overrun frees what is still queued.
    #[test]
    fn bytes_in_flight_count_until_released() {
        let b = Backlog::new(10, 4);
        let (l1, l2) = (lane(&b, 1), lane(&b, 2));
        assert!(out(&b, &l1, "123456"));
        let batch = take(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES).unwrap();
        assert!(out(&b, &l2, "abc"));
        assert!(!out(&b, &l2, "defg"), "the in-flight bytes were not counted");
        assert!(l2.is_stale() && !l1.is_stale());
        b.release(batch.taken);
        assert_eq!(b.queued(), 0);
        // Once written, the bytes no longer count: a whole cap of output fits again.
        assert!(out(&b, &l1, &"z".repeat(10)), "written bytes still count toward the cap");
        assert_eq!(b.overruns(), 1);
    }

    /// Letting go of a lane is not an overrun: no report, and what it held is freed.
    #[test]
    fn a_closed_lane_is_not_reported_and_frees_its_bytes() {
        let (tx, mut reports) = unbounded_channel();
        let b = Backlog::with_reports(10, 4, tx);
        let (l1, l2) = (lane(&b, 1), lane(&b, 2));
        assert!(out(&b, &l1, "12345678"));
        b.close(&l1);
        assert!(l1.is_stale() && out(&b, &l2, &"b".repeat(10)));
        assert_eq!((reports.try_recv().map(|l| l.session()), b.overruns(), b.queued()), (Err(TryRecvError::Empty), 0, 10));
    }

    #[test]
    fn released_bytes_leave_the_backlog_and_wake_a_waiter_below_low_water() {
        let b = Arc::new(Backlog::new(100, 10));
        let lane = Lane::new(1, 1);
        b.open(&lane, info(1, true), 0, encode_output(1, &[b'r'; 200])); // a replay may exceed the cap
        assert_eq!((b.queued(), b.peak()), (200, 200));
        let batch = take(&mut b.state.lock().unwrap(), 1, MAX_FRAME_BYTES).unwrap();
        assert_eq!(batch.taken, Taken { bytes: 200, replay: 200 });
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(async {
            let waiter = tokio::spawn({
                let b = Arc::clone(&b);
                async move { b.below_low_water().await }
            });
            tokio::task::yield_now().await;
            b.release(batch.taken);
            tokio::time::timeout(std::time::Duration::from_secs(5), waiter).await.expect("waiter not woken").unwrap();
        });
        assert!(out(&b, &lane, &"x".repeat(100)) && !out(&b, &lane, "y"));
    }

    fn kib(l: &Lane, n: usize) -> Event {
        Event::Output(l.session, Chunk::new(l.session, &vec![b'x'; n << 10]))
    }

    /// A lane of live session `id` whose `Attached` and a replay of `replay` bytes are queued.
    fn opened(b: &Backlog, id: SessionId, replay: usize) -> Arc<Lane> {
        let lane = Lane::new(u64::from(id), id);
        b.open(&lane, info(id, true), 0, encode_output(id, &vec![b'0' + id as u8; replay]));
        lane
    }

    /// The visible session behind a 2 MiB/s client, just resynced: its 4 MiB replay is being
    /// written (about 2 s) while it keeps writing 100 KiB/s. Its live output queues behind the
    /// replay and is soon older than the age bound, but overrunning it would only replace that
    /// backlog with another 4 MiB replay, over and over: the tab would never stream live. It is
    /// left to the byte cap.
    #[test]
    fn the_visible_session_is_never_overrun_for_age_while_its_replay_is_written() {
        for primary in ["focus", "input"] {
            let b = Backlog::new(MAX_QUEUED, 1 << 20);
            match primary {
                "focus" => b.set_focus(Some(1)),
                _ => b.note_input(1),
            }
            let lane = opened(&b, 1, 4 << 20);
            let replay = take(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES).unwrap();
            assert_eq!(replay.taken.bytes, 4 << 20, "the replay is not in flight");
            let t0 = Instant::now();
            for i in 0..300 {
                assert!(b.push_at(&lane, &kib(&lane, 1), t0 + Duration::from_millis(10 * i)), "{primary}: overrun at {} ms", 10 * i);
            }
            assert_eq!(b.overruns(), 0, "{primary}");
        }
    }

    /// What the age bound is for still holds: a hidden flood behind a slow client is overrun once
    /// its output has waited too long, while the visible session's replay is being written.
    #[test]
    fn a_hidden_flood_is_still_overrun_for_age_while_the_visible_replay_is_written() {
        let b = Backlog::new(MAX_QUEUED, 1 << 20);
        b.set_focus(Some(1));
        let (visible, flood) = (opened(&b, 1, 4 << 20), lane(&b, 2));
        take(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES).unwrap();
        let t0 = Instant::now();
        let mut overrun_at = None;
        for i in 0..300 {
            let at = t0 + Duration::from_millis(10 * i);
            assert!(b.push_at(&visible, &kib(&visible, 1), at), "the visible session was overrun at {} ms", 10 * i);
            if !flood.is_stale() {
                b.push_at(&flood, &kib(&flood, 8), at);
            }
            if flood.is_stale() && overrun_at.is_none() {
                overrun_at = Some(10 * i);
            }
        }
        let at = overrun_at.expect("the hidden flood was never overrun");
        assert!((500..=520).contains(&at), "overrun at {at} ms, not once its output was older than the age bound");
        assert_eq!(b.overruns(), 1);
    }

    /// The primary session is neither what the age bound is measured on nor what it overruns:
    /// however old and big its backlog, a hidden lane whose own output is fresh stays, and a
    /// hidden lane whose output is too old goes, not the primary.
    #[test]
    fn the_age_bound_neither_counts_nor_overruns_the_primary_session() {
        let b = Backlog::new(MAX_QUEUED, 1 << 20).max_age(Duration::from_millis(100));
        b.set_focus(Some(1));
        let (visible, hidden) = (lane(&b, 1), lane(&b, 2));
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        assert!(b.push_at(&visible, &kib(&visible, 1024), t0));
        assert!(b.push_at(&hidden, &kib(&hidden, 100), at(150)) && b.push_at(&hidden, &kib(&hidden, 1), at(200)));
        assert!(!visible.is_stale() && !hidden.is_stale(), "the hidden lane's output had waited 50 ms; only the visible one's was old");
        assert!(b.push_at(&visible, &kib(&visible, 1), at(251)));
        assert!(hidden.is_stale() && !visible.is_stale(), "overrun: visible {}, hidden {}", visible.is_stale(), hidden.is_stale());
    }

    /// The age bound chooses by live output: a quiet tab's replay, however big, does not make it
    /// the lane that holds the client up.
    #[test]
    fn the_age_bound_picks_the_lane_with_the_most_live_output_not_the_biggest_replay() {
        let b = Backlog::new(MAX_QUEUED, 1 << 20).max_age(Duration::from_millis(100));
        b.set_focus(Some(9));
        let (quiet, busy) = (opened(&b, 2, 1 << 20), lane(&b, 3));
        let t0 = Instant::now();
        assert!(b.push_at(&quiet, &kib(&quiet, 10), t0) && b.push_at(&busy, &kib(&busy, 100), t0));
        assert!(b.push_at(&quiet, &kib(&quiet, 1), t0 + Duration::from_millis(101)));
        assert!(busy.is_stale() && !quiet.is_stale(), "overrun: quiet {}, busy {}", quiet.is_stale(), busy.is_stale());
    }

    /// How long a lane has waited is how long its live output has: a replay that waited behind
    /// others is what the client asked for, not output it fell behind on.
    #[test]
    fn a_lanes_age_is_its_live_outputs_not_its_replays() {
        let b = Backlog::new(MAX_QUEUED, 1 << 20).max_age(Duration::from_millis(100));
        b.set_focus(Some(9));
        let t0 = Instant::now();
        let restored = opened(&b, 2, 1 << 20); // queued now, at about t0
        assert!(b.push_at(&restored, &kib(&restored, 100), t0 + Duration::from_millis(150)));
        assert!(b.push_at(&restored, &kib(&restored, 1), t0 + Duration::from_millis(200)));
        assert!(!restored.is_stale(), "overrun for its replay's age");
        assert!(b.push_at(&restored, &kib(&restored, 1), t0 + Duration::from_millis(251)) || restored.is_stale());
        assert!(restored.is_stale(), "its live output waited 101 ms");
    }

    /// The UI restores four tabs with full scrollbacks at once to a 2 MiB/s client: 16 MiB of
    /// replays, twice the cap, which take 8 s to write. The visible tab writes 50 KiB/s, the hidden
    /// ones a status line now and then. Replays are what the client asked for: none is overrun
    /// (to be sent again), each session gets exactly one `Attached` and one whole replay, and the
    /// live output after it.
    #[test]
    fn restoring_full_tabs_to_a_slow_client_overruns_no_replay() {
        const REPLAY: usize = 4 << 20;
        const RATE: f64 = 2.0 * 1024.0 * 1024.0;
        let (tx, mut reports) = unbounded_channel();
        let b = Backlog::with_reports(MAX_QUEUED, 1 << 20, tx);
        b.set_focus(Some(1));
        let lanes: Vec<_> = (1..=4).map(|id| opened(&b, id, REPLAY)).collect();
        let t0 = Instant::now();
        let (mut attached, mut replays, mut live) = ([0; 5], [0; 5], [0; 5]);
        let mut in_flight: Option<(Instant, Batch)> = None;
        for step in 0..1200 {
            let now = t0 + Duration::from_millis(10 * step);
            assert!(b.push_at(&lanes[0], &Event::Output(1, Chunk::new(1, &[b'v'; 512])), now), "the visible tab was overrun");
            if step % 10 == 0 {
                for l in &lanes[1..] {
                    assert!(b.push_at(l, &Event::Output(l.session, Chunk::new(l.session, &[b's'; 200])), now), "hidden {} was overrun", l.session);
                }
            }
            if in_flight.as_ref().is_some_and(|(done, _)| now >= *done) {
                b.release(in_flight.take().unwrap().1.taken);
            }
            if in_flight.is_none()
                && let Some(batch) = take(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES)
            {
                for m in &batch.messages {
                    match m {
                        Message::Text(t) => {
                            if let Ok(ServerMsg::Attached { session, .. }) = serde_json::from_str(t.as_str()) {
                                attached[session.session_id as usize] += 1;
                            }
                        }
                        Message::Binary(f) => {
                            let (id, data) = decode_output(f).unwrap();
                            if data.len() == REPLAY && data.iter().all(|&c| c == b'0' + id as u8) {
                                replays[id as usize] += 1;
                            } else {
                                live[id as usize] += data.len();
                            }
                        }
                        _ => {}
                    }
                }
                let done = now + Duration::from_secs_f64(batch.taken.bytes as f64 / RATE);
                in_flight = Some((done, batch));
            }
        }
        assert_eq!((b.overruns(), reports.try_recv().ok().map(|l| l.session())), (0, None));
        assert_eq!((attached, replays), ([0, 1, 1, 1, 1], [0, 1, 1, 1, 1]));
        assert!(live[1..].iter().all(|&n| n > 0), "no live output after the replays: {live:?}");
    }

    /// Control messages (`Spawned`, `Sessions`, `Error`) keep their place: one queued while the
    /// visible session keeps the writer busy goes out once the visible session's output queued
    /// before it has, before any queued after it, not once the session falls quiet. Nor does it
    /// make the visible session wait for a hidden one's older backlog.
    #[test]
    fn a_control_message_is_not_held_behind_a_busy_primary_session() {
        let b = Backlog::new(MAX_QUEUED, 1);
        let (l, hidden) = (lane(&b, 1), lane(&b, 2));
        b.set_focus(Some(1));
        assert!(out(&b, &hidden, &"h".repeat(MAX_FRAME_BYTES)) && out(&b, &hidden, &"h".repeat(MAX_FRAME_BYTES)));
        let error = r#"{"type":"error","message":"x"}"#.to_string();
        // Whole frames (none merged), "b" queued before the error and "a" after it.
        let frame = |c: &str| c.repeat(MAX_FRAME_BYTES);
        for _ in 0..3 {
            assert!(out(&b, &l, &frame("b")));
        }
        b.send(ServerMsg::Error { message: "x".into() });
        let mut sent = Vec::new();
        for _ in 0..6 {
            // Always more queued for the visible session than a batch takes.
            for _ in 0..2 {
                assert!(out(&b, &l, &frame("a")));
            }
            let batch = take(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES).unwrap();
            b.release(batch.taken);
            sent.extend(shown(batch.messages).into_iter().map(|m| if m == error { m } else { m[..3].to_string() }));
        }
        assert_eq!(sent[..5], ["1:b", "1:b", "1:b", &error, "1:a"], "{sent:?}");
    }

    /// A lane whose replay (a catch-up from 0) has been written: its position is known.
    fn written_lane(b: &Backlog, id: SessionId) -> Arc<Lane> {
        let lane = Lane::new(u64::from(id), id);
        b.open_at(&lane, info(id, true), 0, encode_output(id, b""), 0, Some(0), None);
        assert_eq!(drain(b, usize::MAX, 1024).concat().len(), 2, "Attached and the replay");
        lane
    }

    fn at(b: &Backlog, lane: &Lane, s: &str, end: u64) -> bool {
        b.push(lane, &Event::Output(lane.session, Chunk::new(lane.session, s.as_bytes()).ending_at(end)))
    }

    /// Output merged into one frame moves the lane's position to the end of the last chunk in it:
    /// that is where the client's terminal is once the frame arrives.
    #[test]
    fn a_merged_frame_moves_the_position_to_the_end_of_its_last_chunk() {
        let b = Backlog::new(1024, 1);
        let l = written_lane(&b, 1);
        assert!(at(&b, &l, "ab", 2) && at(&b, &l, "cde", 5));
        assert_eq!(b.write(64), ["1:abcde"], "the two chunks were not merged");
        assert_eq!(b.merged_frames(), 1);
        assert!(at(&b, &l, "f", 6)); // queued, never written
        assert_eq!(b.close(&l), Some(5));
        assert_eq!(l.position(), Some(5), "the lane does not keep where it was left");
    }

    /// The same for a lane that is overrun: it keeps the position the writer had reached.
    #[test]
    fn an_overrun_lane_keeps_the_position_the_writer_reached() {
        let b = Backlog::new(8, 1);
        let (l, other) = (written_lane(&b, 1), written_lane(&b, 2));
        assert!(at(&b, &l, "abc", 3));
        assert_eq!(b.write(64), ["1:abc"]);
        assert!(at(&b, &l, "defgh", 8) && at(&b, &other, "1234", 4));
        assert!(l.is_stale() && !other.is_stale());
        assert_eq!(l.position(), Some(3));
    }

    /// Answering a `resume` of a lane that streamed while hidden: `Attached` (catch-up) and an
    /// empty frame, after everything already queued, and the position moves to where it ends.
    #[test]
    fn a_hidden_lane_shown_again_is_marked_caught_up_after_what_it_holds() {
        let b = Backlog::new(1024, 1);
        let l = written_lane(&b, 3);
        assert!(at(&b, &l, "queued", 6));
        assert!(b.caught_up(&l, info(3, true), 4, 6));
        assert_eq!(
            all(&b),
            ["3:queued".to_string(), r#"{"type":"attached","session":{"session_id":3,"title":"S03 · Shell","program":"shell","alive":true,"exit_code":null},"kitty_flags":4,"catch_up":true}"#.into(), "3:".into()]
        );
        assert_eq!(b.close(&l), Some(6));
        assert!(!b.caught_up(&l, info(3, true), 4, 6), "marked a lane that is gone");
    }

    /// A lingering (hidden) lane: its output waits until it is `HIDDEN_LINGER` old, merged with
    /// what came meanwhile, then goes as one frame. Other lanes' output does not wait for it.
    #[test]
    fn a_lingering_lanes_output_waits_and_goes_merged() {
        let b = Backlog::new(1024, 1).linger(HIDDEN_LINGER);
        let (hidden, other) = (lane(&b, 1), lane(&b, 2));
        hidden.set_lingers(true);
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        for (i, s) in ["a", "b", "c"].into_iter().enumerate() {
            assert!(b.push_at(&hidden, &Event::Output(1, Chunk::new(1, s.as_bytes())), ms(80 * i as u64)));
        }
        assert!(b.push_at(&other, &Event::Output(2, Chunk::new(2, b"x")), ms(100)));
        let at = |now| take_at(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES, now).map(|batch| shown(batch.messages));
        assert_eq!(at(ms(200)), Some(vec!["2:x".to_string()]), "the other lane waited, or the hidden one did not");
        assert_eq!(at(ms(249)), None);
        assert_eq!(b.state.lock().unwrap().next_due(), Some(ms(250)));
        assert_eq!(at(ms(250)), Some(vec!["1:abc".to_string()]));
        hidden.set_lingers(false);
        assert!(b.push_at(&hidden, &Event::Output(1, Chunk::new(1, b"d")), ms(300)));
        assert_eq!(at(ms(300)), Some(vec!["1:d".to_string()]), "shown again, it still lingers");
    }

    /// A query the supervisor knows (here DA1, an app's startup sentinel), a control message or a
    /// catch-up behind lingering output sends it at once, with what is before it; so does the
    /// connection finishing; the primary session never lingers.
    #[test]
    fn a_query_a_message_or_the_end_sends_lingering_output_at_once() {
        let t0 = Instant::now();
        let setup = || {
            let b = Backlog::new(1024, 1).linger(HIDDEN_LINGER);
            let l = lane(&b, 1);
            l.set_lingers(true);
            assert!(b.push_at(&l, &Event::Output(1, Chunk::new(1, b"redraw")), t0));
            (b, l)
        };
        let now = |b: &Backlog| take_at(&mut b.state.lock().unwrap(), WRITE_BATCH, MAX_FRAME_BYTES, t0).map(|batch| shown(batch.messages));
        let (b, l) = setup();
        assert_eq!(now(&b), None);
        assert!(b.push_at(&l, &Event::Output(1, Chunk::new(1, b"\x1b[c").with_replies(b"\x1b[?1;2c")), t0));
        assert_eq!(now(&b), Some(vec!["1:redraw\x1b[c".to_string()]), "a query lingered");
        let (b, l) = setup();
        assert!(b.push_at(&l, &Event::Kitty(1, 3), t0));
        assert_eq!(now(&b), Some(vec!["1:redraw".to_string(), r#"{"type":"kitty","session_id":1,"flags":3}"#.into()]));
        let (b, l) = setup();
        assert!(b.caught_up(&l, info(1, true), 0, 6));
        assert_eq!(now(&b).map(|m| m.len()), Some(3), "the redraw, Attached and the empty frame");
        let (b, _l) = setup();
        b.finish();
        assert_eq!(now(&b), Some(vec!["1:redraw".to_string()]), "lingered while finishing");
        let (b, _l) = setup();
        b.set_focus(Some(1));
        assert_eq!(now(&b), Some(vec!["1:redraw".to_string()]), "the primary session lingered");
    }

    /// The writer, with only lingering output queued, wakes when it is due, not before and not
    /// only at the next push.
    #[tokio::test]
    async fn the_writer_wakes_for_lingering_output_when_it_is_due() {
        let b = Backlog::new(1024, 1).linger(HIDDEN_LINGER);
        let l = lane(&b, 1);
        l.set_lingers(true);
        let t0 = Instant::now();
        assert!(b.push(&l, &Event::Output(1, Chunk::new(1, b"s"))));
        let batch = tokio::time::timeout(Duration::from_secs(5), b.next()).await.expect("never woke").unwrap();
        assert_eq!(shown(batch.messages), ["1:s"]);
        let waited = t0.elapsed();
        // Tokio's timers on Windows tick at about 15.6 ms.
        assert!(waited >= HIDDEN_LINGER && waited < HIDDEN_LINGER + Duration::from_millis(100), "woke after {waited:?}");
    }

    const MAX_QUEUED: usize = 8 << 20;

    /// After `finish`, what is queued still goes out, then the writer is told to stop.
    #[tokio::test]
    async fn finish_lets_the_writer_send_what_is_left_then_stop() {
        let b = Backlog::new(100, 10);
        b.send(ServerMsg::Error { message: "bye".into() });
        b.finish();
        b.send(ServerMsg::Error { message: "late".into() });
        assert_eq!(shown(b.next().await.unwrap().messages), [r#"{"type":"error","message":"bye"}"#]);
        assert!(b.next().await.is_none());
    }
}
