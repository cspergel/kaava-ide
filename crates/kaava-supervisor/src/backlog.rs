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
//! Everything else, control messages included, goes in the order it was queued. Nothing a client does depends on the order
//! of two sessions' output, so a keystroke echo never waits behind other sessions' backlog; it
//! waits at most for one [`WRITE_BATCH`] already being written, plus what the socket holds.
//!
//! # The bound: fair overrun
//!
//! Every queued byte (live output and replays, from when it is queued until the writer has
//! written it) counts toward the connection's cap. Output that would take the count past it is
//! queued only after the lanes *responsible* are overrun: each time the one holding the largest
//! share of the queued bytes, where the primary session's share (and the input session's, if the
//! client names a focus) counts [`PROTECTED_WEIGHT`] times less. That may be the arriving output's
//! own lane, and it is then dropped. Output that has waited longer than [`MAX_QUEUE_AGE`] also
//! overruns the lane holding the most (if it holds at least [`AGE_OVERRUN_MIN`]): the byte cap
//! bounds memory, the age bounds how far behind the client is. Quiet sessions hold little, so they
//! are overrun last. An overrun lane is marked stale, everything it has queued is dropped at once
//! (so the bytes are freed even while the socket is blocked), and it is reported to the
//! connection, which resyncs it later. A session never waits on a backlog.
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

/// One attachment of a session to one connection. Set stale when it is overrun or let go of;
/// nothing more is queued for it then, and what it had queued is gone.
#[derive(Debug)]
pub struct Lane {
    id: u64,
    session: SessionId,
    stale: AtomicBool,
}

impl Lane {
    pub fn new(id: u64, session: SessionId) -> Arc<Self> {
        Arc::new(Self { id, session, stale: AtomicBool::new(false) })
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
    /// A whole output frame.
    Replay(Vec<u8>),
    Msg(ServerMsg),
}

impl Item {
    /// What it counts toward the cap: its output bytes.
    fn bytes(&self) -> usize {
        match self {
            Item::Output(c) => c.len(),
            Item::Replay(f) => f.len() - FRAME_HEADER,
            Item::Msg(_) => 0,
        }
    }
}

struct Queue {
    lane: Arc<Lane>,
    /// With the sequence number each was queued with (across the connection's lanes) and when.
    items: VecDeque<(u64, Instant, Item)>,
    /// The output bytes in `items`.
    queued: usize,
}

impl Queue {
    /// The next message: its front item, with the output queued right behind it merged in.
    fn pop_message(&mut self, max_frame: usize) -> (Message, usize) {
        let (_, _, first) = self.items.pop_front().expect("pop from an empty lane");
        let (msg, n) = match first {
            Item::Msg(m) => (text(&m), 0),
            Item::Replay(frame) => {
                let n = frame.len() - FRAME_HEADER;
                (Message::Binary(frame.into()), n)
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
                let msg = if let [only] = &run[..] {
                    Message::Binary(only.frame())
                } else {
                    let mut frame = Vec::with_capacity(FRAME_HEADER + len);
                    frame.extend_from_slice(&self.lane.session.to_le_bytes());
                    for c in &run {
                        frame.extend_from_slice(c);
                    }
                    Message::Binary(frame.into())
                };
                (msg, len)
            }
        };
        self.queued -= n;
        (msg, n)
    }
}

fn text(m: &ServerMsg) -> Message {
    Message::Text(serde_json::to_string(m).expect("ServerMsg serializes").into())
}

#[derive(Default)]
struct State {
    /// Bytes in the lanes plus bytes the writer has taken and not yet released.
    queued: usize,
    peak: usize,
    overruns: usize,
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
        let n = item.bytes();
        let q = self.lanes.get_mut(&lane).expect("push to an open lane");
        q.items.push_back((self.seq, now, item));
        q.queued += n;
        self.queued += n;
        self.peak = self.peak.max(self.queued);
    }

    fn primary(&self) -> Option<SessionId> {
        self.focus.or(self.input)
    }

    fn protected(&self, session: SessionId) -> bool {
        Some(session) == self.focus || Some(session) == self.input
    }

    /// The lane to overrun next: the largest weighted share of what the lanes hold, among those
    /// holding at least `min` bytes.
    fn victim(&self, min: usize) -> Option<u64> {
        self.lanes
            .values()
            .filter(|q| q.queued > 0 && q.queued >= min)
            .max_by_key(|q| if self.protected(q.lane.session) { q.queued / PROTECTED_WEIGHT } else { q.queued })
            .map(|q| q.lane.id)
    }

    /// When the longest-waiting item still queued was queued.
    fn oldest(&self) -> Option<Instant> {
        self.lanes.values().filter_map(|q| q.items.front().map(|(_, at, _)| *at)).min()
    }

    /// Removes a lane and everything it holds; marks it stale.
    fn remove(&mut self, lane: u64) -> Option<Arc<Lane>> {
        let q = self.lanes.remove(&lane)?;
        q.lane.set_stale();
        self.queued -= q.queued;
        Some(q.lane)
    }

    fn is_empty(&self) -> bool {
        self.control.is_empty() && self.lanes.values().all(|q| q.items.is_empty())
    }
}

/// What the writer sends next, and the output bytes in it (to [`Backlog::release`] once written).
#[derive(Debug)]
pub struct Batch {
    pub messages: Vec<Message>,
    pub bytes: usize,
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
}

impl Backlog {
    /// `cap`: most output bytes queued; `low_water`: see [`Self::below_low_water`].
    pub fn new(cap: usize, low_water: usize) -> Self {
        Self { cap, low_water, max_age: MAX_QUEUE_AGE, state: Mutex::default(), ready: Notify::new(), drained: Notify::new(), reports: None }
    }

    /// With output allowed to wait `max_age` instead of [`MAX_QUEUE_AGE`].
    pub fn max_age(self, max_age: Duration) -> Self {
        Self { max_age, ..self }
    }

    /// As [`Self::new`]; every lane it overruns is sent to `reports`.
    pub fn with_reports(cap: usize, low_water: usize, reports: UnboundedSender<Arc<Lane>>) -> Self {
        Self { reports: Some(reports), ..Self::new(cap, low_water) }
    }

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

    /// The output bytes `lane` holds (0 once it is gone).
    pub fn queued_for(&self, lane: &Lane) -> usize {
        self.state.lock().unwrap().lanes.get(&lane.id).map_or(0, |q| q.queued)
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

    /// Whether the client says which session it shows (so any other is hidden).
    pub fn focus_known(&self) -> bool {
        self.state.lock().unwrap().focus.is_some()
    }

    /// A control message that belongs to no attachment.
    pub fn send(&self, msg: ServerMsg) {
        let mut st = self.state.lock().unwrap();
        if st.finished {
            return;
        }
        st.push_control(msg);
        drop(st);
        self.ready.notify_one();
    }

    /// Opens `lane` with what an attachment starts with: `Attached`, the replay frame (counted
    /// whatever the cap: the client asked for it, or is being resynced) and, for a session that
    /// has ended, `Exited`.
    pub(crate) fn open(&self, lane: &Arc<Lane>, info: SessionInfo, replay_frame: Vec<u8>) {
        let mut st = self.state.lock().unwrap();
        if st.finished {
            lane.set_stale();
            return;
        }
        let (alive, exit_code, now) = (info.alive, info.exit_code, Instant::now());
        st.lanes.insert(lane.id, Queue { lane: Arc::clone(lane), items: VecDeque::new(), queued: 0 });
        st.push(lane.id, Item::Msg(ServerMsg::Attached { session: info }), now);
        st.push(lane.id, Item::Replay(replay_frame), now);
        if !alive {
            st.push(lane.id, Item::Msg(ServerMsg::Exited { session_id: lane.session, exit_code }), now);
        }
        drop(st);
        self.ready.notify_one();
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
            Event::Exited(session_id, exit_code) => (Item::Msg(ServerMsg::Exited { session_id: *session_id, exit_code: *exit_code }), 0),
        };
        let mut overrun = Vec::new();
        let (accepted, before, after) = {
            let mut st = self.state.lock().unwrap();
            let before = st.queued;
            // Fallen too far behind: whoever holds the most goes, if that is a real share.
            if n > 0
                && st.oldest().is_some_and(|at| now.saturating_duration_since(at) > self.max_age)
                && let Some(victim) = st.victim(AGE_OVERRUN_MIN)
            {
                st.overruns += 1;
                overrun.extend(st.remove(victim));
            }
            let accepted = loop {
                if st.finished || !st.lanes.contains_key(&lane.id) {
                    break false;
                }
                if n == 0 || st.queued + n <= self.cap {
                    st.push(lane.id, item, now);
                    break true;
                }
                // If dropping everything still queued would not make room (the rest is being
                // written, or the chunk alone is too big), dropping others helps no one: the
                // arriving lane goes.
                let droppable: usize = st.lanes.values().map(|q| q.queued).sum();
                let victim = if st.queued - droppable + n > self.cap { lane.id } else { st.victim(0).unwrap_or(lane.id) };
                st.overruns += 1;
                overrun.extend(st.remove(victim));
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

    /// The connection lets go of `lane`: it is stale and what it holds is dropped. Not an overrun.
    pub fn close(&self, lane: &Lane) {
        lane.set_stale();
        let (before, after) = {
            let mut st = self.state.lock().unwrap();
            let before = st.queued;
            st.remove(lane.id);
            (before, st.queued)
        };
        self.crossed(before, after);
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
        }
        st.lanes.clear();
        st.queued = 0;
    }

    /// The next messages to send, in order, as soon as there are any: the primary session's
    /// output, then everything else in the order it was queued, up to about
    /// [`WRITE_BATCH`] output bytes. `None` once finished and empty. Never waits while something
    /// is queued.
    pub async fn next(&self) -> Option<Batch> {
        loop {
            let ready = self.ready.notified();
            tokio::pin!(ready);
            ready.as_mut().enable();
            {
                let mut st = self.state.lock().unwrap();
                if let Some(b) = take(&mut st, WRITE_BATCH, MAX_FRAME_BYTES) {
                    return Some(b);
                }
                if st.finished {
                    return None;
                }
            }
            ready.await;
        }
    }

    /// `n` output bytes of a [`Batch`] have been written (or the write failed).
    pub fn release(&self, n: usize) {
        if n == 0 {
            return;
        }
        let (before, after) = {
            let mut st = self.state.lock().unwrap();
            let before = st.queued;
            debug_assert!(before >= n, "released {n} of {before} queued bytes");
            st.queued -= n;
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

/// Takes the next batch (see [`Backlog::next`]); its bytes stay counted until released.
fn take(st: &mut State, budget: usize, max_frame: usize) -> Option<Batch> {
    if st.is_empty() {
        return None;
    }
    let mut messages = Vec::new();
    let mut bytes = 0;
    let primary = st.primary();
    while bytes < budget {
        // The primary lane first, then whatever was queued first (a control message counts as
        // its own lane); `None` is a control message.
        let lane = st
            .lanes
            .values()
            .filter_map(|q| q.items.front().map(|(seq, _, _)| (Some(q.lane.session) != primary, *seq, Some(q.lane.id))));
        let control = st.control.front().map(|(seq, _)| (true, *seq, None));
        match lane.chain(control).min() {
            None => break,
            Some((_, _, None)) => {
                let (_, m) = st.control.pop_front().expect("picked");
                messages.push(text(&m));
            }
            Some((_, _, Some(id))) => {
                let (m, n) = st.lanes.get_mut(&id).expect("picked from the map").pop_message(max_frame);
                messages.push(m);
                bytes += n;
            }
        }
    }
    Some(Batch { messages, bytes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kaava_ipc::{Program, decode_output, encode_output};
    use tokio::sync::mpsc::{error::TryRecvError, unbounded_channel};

    fn info(id: SessionId, alive: bool) -> SessionInfo {
        SessionInfo { session_id: id, title: format!("S{id:02} · Shell"), program: Program::Shell, alive, exit_code: (!alive).then_some(2) }
    }

    /// A lane of session `id` with an empty replay, its `Attached` and replay already taken.
    fn lane(b: &Backlog, id: SessionId) -> Arc<Lane> {
        let lane = Lane::new(u64::from(id), id);
        b.open(&lane, info(id, true), encode_output(id, b""));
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
            b.release(batch.bytes);
            batches.push(shown(batch.messages));
        }
        batches
    }

    fn all(b: &Backlog) -> Vec<String> {
        drain(b, usize::MAX, 1024).concat()
    }

    const EXITED_3: &str = r#"{"type":"exited","session_id":3,"exit_code":2}"#;

    /// An empty scrollback still gets its replay frame (header only), so the client never has to
    /// guess whether the next frame is the replay or live output.
    #[test]
    fn an_attachment_starts_with_attached_then_the_replay_even_when_it_is_empty() {
        let b = Backlog::new(1024, 1);
        b.open(&Lane::new(1, 3), info(3, true), encode_output(3, b""));
        assert_eq!(all(&b), vec![r#"{"type":"attached","session":{"session_id":3,"title":"S03 · Shell","program":"shell","alive":true,"exit_code":null}}"#.to_string(), "3:".into()]);
    }

    #[test]
    fn an_attachment_of_an_exited_session_ends_with_its_exit() {
        let b = Backlog::new(1024, 1);
        b.open(&Lane::new(1, 3), info(3, false), encode_output(3, b"bye"));
        assert_eq!(all(&b)[1..], ["3:bye".to_string(), EXITED_3.into()]);
        assert_eq!(b.queued(), 0);
    }

    /// The replay frame is not merged with the live output after it, and does not swallow or
    /// reorder it.
    #[test]
    fn the_replay_frame_stays_its_own_frame_before_live_output() {
        let b = Backlog::new(1024, 1);
        let lane = Lane::new(1, 1);
        b.open(&lane, info(1, true), encode_output(1, b"history"));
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
        assert!(b.push(&l, &Event::Exited(1, Some(0))));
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
        assert_eq!((first.messages.len(), first.bytes), (3, 300));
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
        b.release(batch.bytes);
        assert_eq!(b.queued(), 0);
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
        b.open(&lane, info(1, true), encode_output(1, &[b'r'; 200])); // a replay may exceed the cap
        assert_eq!((b.queued(), b.peak()), (200, 200));
        let batch = take(&mut b.state.lock().unwrap(), 1, MAX_FRAME_BYTES).unwrap();
        assert_eq!(batch.bytes, 200);
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        rt.block_on(async {
            let waiter = tokio::spawn({
                let b = Arc::clone(&b);
                async move { b.below_low_water().await }
            });
            tokio::task::yield_now().await;
            b.release(batch.bytes);
            tokio::time::timeout(std::time::Duration::from_secs(5), waiter).await.expect("waiter not woken").unwrap();
        });
        assert!(out(&b, &lane, &"x".repeat(100)) && !out(&b, &lane, "y"));
    }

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
