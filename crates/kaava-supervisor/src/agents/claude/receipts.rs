//! The composer's receipts from Claude's own transcript (the controller plan, M1.2; MC5), read-only:
//! after a message is typed (`sent`), the Spy's tailer reads the session's transcript as it always
//! does, and each prompt it finds there ([`tail::Prompt`], a hash of its text, never the text) is
//! matched to the messages typed into that session.
//!
//! - **`delivered`:** a `user` record, or a `queue-operation` enqueue (Claude was working and
//!   queued it), whose text's hash is the message's, recorded no earlier than the message was typed
//!   (less [`SLACK_MS`]). Each record delivers one message at most, the oldest waiting. The text
//!   Claude shows as "[Pasted text #1]" is whole in the transcript, so it matches too.
//! - **`started`:** after `delivered`, the session's settled title turned to a spinner, having been
//!   seen not spinning since the message was typed: a message queued while Claude works is started
//!   only by the turn after the one under way.
//! - **`not_seen`:** no `delivered` [`NOT_SEEN_AFTER`] after `sent`: the honest failure. It is said
//!   once; a record that comes later still delivers it.
//!
//! **No timer while nothing waits:** one thread, started at the first message, sleeps on a condvar
//! with no deadline while no receipt is pending. A pending receipt is forgotten
//! [`FORGET_AFTER`] after its `sent`, or when its connection is gone.
//!
//! **Lock order:** `sessions` (the caller's, for [`Receipts::sent`] and [`Receipts::phase`]), then
//! this hub's own lock; nothing here takes `sessions`.

use std::{
    collections::HashMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use kaava_ipc::{ReceiptState, ServerMsg, SessionId};

use super::clock;
use crate::agents::record::Prompt;
use crate::backlog::Backlog;

/// A message not seen in its session's transcript this long after it was typed is `not_seen`.
pub const NOT_SEEN_AFTER: Duration = Duration::from_secs(5);
/// A pending receipt is dropped this long after its message was typed (no `started` ever came).
pub const FORGET_AFTER: Duration = Duration::from_secs(10 * 60);
/// A record's time may be this much before the message's `sent` (its clock's rounding) and still
/// deliver it.
pub const SLACK_MS: u64 = 50;

/// One message typed into one session, waiting for its transcript's receipts.
struct Pending {
    id: String,
    session: SessionId,
    hash: u64,
    sent_ms: u64,
    sent: Instant,
    sink: Arc<Backlog>,
    delivered: bool,
    not_seen: bool,
    /// Seen not spinning since it was typed (or not spinning then).
    armed: bool,
    /// Seen spinning after `armed`.
    spun: bool,
}

#[derive(Default)]
struct State {
    pending: Vec<Pending>,
    /// When a message was last typed into each session (Unix ms): the review card's "changes asked".
    asked: HashMap<SessionId, u64>,
    thread: bool,
}

/// The receipts hub (see the module docs). One per supervisor.
#[derive(Default)]
pub struct Receipts {
    state: Mutex<State>,
    wake: Condvar,
    /// Pending receipts: a signals poll with none looks no further (no lock).
    count: AtomicUsize,
    /// Told each `sent` and `started` (the playbook runner's: the controller plan, M2.2).
    hook: std::sync::OnceLock<ReceiptHook>,
}

/// What [`Receipts::on_receipt`] is told: a message's id, its session and its receipt. Called with
/// the caller's locks held (`sessions` for `sent`, this hub's own for `started`): it takes no
/// lock but its own.
pub type ReceiptHook = Arc<dyn Fn(&str, SessionId, ReceiptState) + Send + Sync>;

fn tell(p: &Pending, state: ReceiptState) {
    p.sink.send(ServerMsg::Receipt { id: p.id.clone(), session_id: p.session, state, reason: None });
}

impl Receipts {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// From now on, `hook` is told each message's `sent` and `started` (the playbook runner).
    pub fn on_receipt(&self, hook: ReceiptHook) {
        let _ = self.hook.set(hook);
    }

    /// Message `id` was typed into `session` just now (its `sent` receipt is on its way to `sink`):
    /// its text's hash `hash` ([`super::tail::prompt_hash`]), and whether the session was working
    /// then (`working`).
    pub fn sent(self: &Arc<Self>, id: &str, session: SessionId, hash: u64, working: bool, sink: &Arc<Backlog>) {
        self.sent_at(id, session, hash, working, sink, Instant::now(), clock::now_ms());
    }

    /// [`Self::sent`] at `now` (Unix ms `now_ms`).
    #[allow(clippy::too_many_arguments)]
    pub fn sent_at(self: &Arc<Self>, id: &str, session: SessionId, hash: u64, working: bool, sink: &Arc<Backlog>, now: Instant, now_ms: u64) {
        let mut st = self.state.lock().unwrap();
        st.pending.push(Pending { id: id.to_owned(), session, hash, sent_ms: now_ms, sent: now, sink: Arc::clone(sink), delivered: false, not_seen: false, armed: !working, spun: false });
        st.asked.insert(session, now_ms);
        self.count.store(st.pending.len(), Ordering::Release);
        if let Some(h) = self.hook.get() {
            h(id, session, ReceiptState::Sent);
        }
        if !st.thread {
            let me = Arc::downgrade(self);
            st.thread = std::thread::Builder::new()
                .name("receipts".into())
                .spawn(move || {
                    while let Some(r) = me.upgrade() {
                        if !r.wait() {
                            return;
                        }
                    }
                })
                .is_ok();
        }
        drop(st);
        self.wake.notify_one();
    }

    /// The prompts the Spy read from `session`'s lead transcript, in order: each delivers the
    /// oldest message waiting with its hash, recorded no earlier than it was typed.
    pub fn prompts(&self, session: SessionId, prompts: &[Prompt]) {
        if self.count.load(Ordering::Acquire) == 0 || prompts.is_empty() {
            return;
        }
        let mut st = self.state.lock().unwrap();
        for pr in prompts {
            let Some(p) = st.pending.iter_mut().find(|p| p.session == session && !p.delivered && pr.matches(p.hash) && pr.at.is_none_or(|at| at + SLACK_MS >= p.sent_ms)) else { continue };
            p.delivered = true;
            tell(p, ReceiptState::Delivered);
        }
        Self::settle(&mut st, self.hook.get());
        self.count.store(st.pending.len(), Ordering::Release);
    }

    /// `session`'s settled title is a spinner (`working`) or not, as of a signals poll.
    pub fn phase(&self, session: SessionId, working: bool) {
        if self.count.load(Ordering::Acquire) == 0 {
            return;
        }
        let mut st = self.state.lock().unwrap();
        for p in st.pending.iter_mut().filter(|p| p.session == session) {
            if !working {
                p.armed = true;
            } else if p.armed {
                p.spun = true;
            }
        }
        Self::settle(&mut st, self.hook.get());
        self.count.store(st.pending.len(), Ordering::Release);
    }

    /// Each message delivered and spun is `started`, and done with.
    fn settle(st: &mut State, hook: Option<&ReceiptHook>) {
        st.pending.retain(|p| {
            if p.delivered && p.spun {
                tell(p, ReceiptState::Started);
                if let Some(h) = hook {
                    h(&p.id, p.session, ReceiptState::Started);
                }
                return false;
            }
            true
        });
    }

    /// Says `not_seen` of each message typed [`NOT_SEEN_AFTER`] ago or more and not delivered, and
    /// forgets the ones past [`FORGET_AFTER`] or whose connection has gone. The next deadline, if
    /// any receipt is pending.
    pub fn tick(&self, now: Instant) -> Option<Instant> {
        let mut st = self.state.lock().unwrap();
        st.pending.retain(|p| !p.sink.is_finished() && now < p.sent + FORGET_AFTER);
        for p in st.pending.iter_mut().filter(|p| !p.delivered && !p.not_seen && now >= p.sent + NOT_SEEN_AFTER) {
            p.not_seen = true;
            tell(p, ReceiptState::NotSeen);
        }
        self.count.store(st.pending.len(), Ordering::Release);
        st.pending.iter().map(|p| if p.delivered || p.not_seen { p.sent + FORGET_AFTER } else { p.sent + NOT_SEEN_AFTER }).min()
    }

    /// The thread's one wait: until the next deadline, or (none pending) until a message is typed.
    /// False once nothing will ever be pending again (the hub is going).
    fn wait(&self) -> bool {
        let next = self.tick(Instant::now());
        let st = self.state.lock().unwrap();
        // A message typed between the tick and this lock is seen by the next tick.
        let pending = st.pending.len();
        let _st = match next {
            Some(at) => self.wake.wait_timeout(st, at.saturating_duration_since(Instant::now())).unwrap().0,
            None if pending == 0 => self.wake.wait_timeout(st, Duration::from_secs(3600)).unwrap().0,
            None => st,
        };
        true
    }

    /// Whether a message was typed into `session` at or after `since` (Unix ms; `None`: ever): the
    /// review card's "changes asked".
    pub fn asked_since(&self, session: SessionId, since: Option<u64>) -> bool {
        self.state.lock().unwrap().asked.get(&session).is_some_and(|&at| since.is_none_or(|s| at >= s))
    }

    /// Receipts pending now (tests).
    pub fn pending(&self) -> usize {
        self.count.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::claude::tail::{self, prompt_hash};

    const G: &str = "8d0b7e52-1c94-4a3f-b6e2-5f9a0c3d1e74";

    fn states(b: &Backlog) -> Vec<String> {
        b.write(usize::MAX)
            .into_iter()
            .filter_map(|t| {
                let v: serde_json::Value = serde_json::from_str(&t).ok()?;
                (v["type"] == "receipt").then(|| format!("{} {}", v["id"].as_str().unwrap(), v["state"].as_str().unwrap()))
            })
            .collect()
    }

    fn prompt(text: &str, at: u64) -> Prompt {
        Prompt { hash: prompt_hash(text), at: Some(at), queued: false, alt: None }
    }

    fn user(text: &str, ts: &str) -> String {
        format!("{{\"type\":\"user\",\"sessionId\":\"{G}\",\"timestamp\":\"{ts}\",\"message\":{{\"role\":\"user\",\"content\":{}}}}}\n", serde_json::to_string(text).unwrap())
    }

    /// The hash: a paste's CRs are the transcript's `\n`s, its ends trimmed; another text differs.
    #[test]
    fn the_hash_matches_a_paste_to_its_record() {
        assert_eq!(prompt_hash("fix it\rnow\r\n"), prompt_hash("fix it\nnow"));
        assert_eq!(prompt_hash("a\r\nb"), prompt_hash("a\nb"));
        assert_ne!(prompt_hash("a\n\nb"), prompt_hash("a\nb"), "two line ends made one");
        assert_ne!(prompt_hash("fix it"), prompt_hash("fix it!"));
    }

    /// The tailer's prompts: a plain `user` prompt and a queued one are prompts; a tool result, a
    /// meta record, a sidechain's and another conversation's are not. A long pasted text ("[Pasted
    /// text #1]" on screen) is whole in the record, and matches.
    #[test]
    fn the_tailer_finds_the_prompts_and_nothing_else() {
        let long = "line one\n".repeat(40);
        let mut s = user("hello", "2026-11-26T14:00:00.000Z");
        s += &format!("{{\"type\":\"queue-operation\",\"operation\":\"enqueue\",\"timestamp\":\"2026-11-26T14:00:01.000Z\",\"sessionId\":\"{G}\",\"content\":\"queued one\"}}\n");
        s += &format!("{{\"type\":\"user\",\"isMeta\":true,\"sessionId\":\"{G}\",\"message\":{{\"role\":\"user\",\"content\":\"caveat\"}}}}\n");
        s += &format!("{{\"type\":\"user\",\"isSidechain\":true,\"sessionId\":\"{G}\",\"message\":{{\"role\":\"user\",\"content\":\"child's prompt\"}}}}\n");
        s += &format!("{{\"type\":\"user\",\"sessionId\":\"{G}\",\"message\":{{\"role\":\"user\",\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"t1\",\"content\":\"ok\"}}]}}}}\n");
        s += &user("other", "2026-11-26T14:00:02.000Z").replace(G, "another-conversation");
        s += &user(&long, "2026-11-26T14:00:03.000Z");
        let got = tail::prompts(s.as_bytes(), G);
        let hashes: Vec<(u64, bool)> = got.iter().map(|p| (p.hash, p.queued)).collect();
        assert_eq!(hashes, [(prompt_hash("hello"), false), (prompt_hash("queued one"), true), (prompt_hash(&long.replace('\n', "\r")), false)]);
        assert_eq!(got[0].at, clock::parse("2026-11-26T14:00:00.000Z"));
    }

    /// E2E run 4: Claude Code 2.1.330 records a composer paste wrapped in `<pasted_content>`; the
    /// message Kaava filled (typed with CRs) is delivered by it, alone or after typed words.
    #[test]
    fn a_wrapped_paste_in_the_transcript_delivers_the_filled_message() {
        let filled = "Build the spec.\nTests first.";
        let mut s = user("\n\n<pasted_content id=\"46be\">\nBuild the spec.\nTests first.\n</pasted_content id=\"46be\">\n", "2026-11-26T14:00:00.000Z");
        s += &user("ack B1 \n\n<pasted_content id=\"7f\">\nkeep going\n</pasted_content id=\"7f\">\n", "2026-11-26T14:00:01.000Z");
        let got = tail::prompts(s.as_bytes(), G);
        let r = Receipts::new();
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let sent = clock::parse("2026-11-26T14:00:00.000Z").unwrap() - 100;
        r.sent_at("m1", 1, prompt_hash(&filled.replace('\n', "\r")), true, &b, Instant::now(), sent);
        r.sent_at("m2", 1, prompt_hash("keep going"), true, &b, Instant::now(), sent);
        r.prompts(1, &got);
        assert_eq!(states(&b), ["m1 delivered", "m2 delivered"]);
    }

    /// C4: Delivered only after the transcript shows the text; Started only after a spinner that
    /// follows a non-spinning state; Delivered is never said on Sent alone.
    #[test]
    fn delivered_then_started_and_never_on_sent_alone() {
        let r = Receipts::new();
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let t0 = Instant::now();
        r.sent_at("m1", 1, prompt_hash("fix it"), false, &b, t0, 10_000);
        r.phase(1, true); // its turn started before the Spy read the record
        assert_eq!(states(&b), Vec::<String>::new(), "a receipt on Sent alone");
        r.prompts(2, &[prompt("fix it", 10_001)]); // another tab's record
        r.prompts(1, &[prompt("fix that", 10_001)]); // another text
        assert_eq!(states(&b), Vec::<String>::new(), "delivered by another tab or text");
        r.prompts(1, &[prompt("fix it", 10_001)]);
        assert_eq!(states(&b), ["m1 delivered", "m1 started"]);
        assert_eq!(r.pending(), 0);
        r.prompts(1, &[prompt("fix it", 10_002)]);
        assert_eq!(states(&b), Vec::<String>::new(), "delivered twice");
    }

    /// A record from before the send (the same words typed by hand earlier) delivers nothing: the
    /// boundary is the send's time less SLACK_MS.
    #[test]
    fn an_older_record_of_the_same_text_is_not_a_delivery() {
        let r = Receipts::new();
        let b = Arc::new(Backlog::new(1 << 20, 1));
        r.sent_at("m1", 1, prompt_hash("go"), false, &b, Instant::now(), 10_000);
        r.prompts(1, &[prompt("go", 10_000 - SLACK_MS - 1)]);
        assert_eq!(states(&b), Vec::<String>::new());
        r.prompts(1, &[prompt("go", 10_000 - SLACK_MS)]);
        assert_eq!(states(&b), ["m1 delivered"]);
    }

    /// Send now into a working tab: queued, delivered by the enqueue, and started only after the
    /// turn under way ends and the next one spins.
    #[test]
    fn a_queued_message_starts_with_the_next_turn() {
        let r = Receipts::new();
        let b = Arc::new(Backlog::new(1 << 20, 1));
        r.sent_at("m1", 1, prompt_hash("next"), true, &b, Instant::now(), 10_000);
        r.prompts(1, &[Prompt { hash: prompt_hash("next"), at: Some(10_010), queued: true, alt: None }]);
        r.phase(1, true);
        assert_eq!(states(&b), ["m1 delivered"], "started by the turn already under way");
        r.phase(1, false);
        r.phase(1, true);
        assert_eq!(states(&b), ["m1 started"]);
    }

    /// Not seen after 5 s (not 1 ms sooner), said once; a late record still delivers it. Each record
    /// delivers one message: two of the same text need two.
    #[test]
    fn not_seen_after_five_seconds_then_a_late_delivery() {
        let r = Receipts::new();
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let t0 = Instant::now();
        r.sent_at("m1", 1, prompt_hash("x"), false, &b, t0, 10_000);
        r.sent_at("m2", 1, prompt_hash("x"), false, &b, t0, 10_000);
        assert_eq!(r.tick(t0 + NOT_SEEN_AFTER - Duration::from_millis(1)), Some(t0 + NOT_SEEN_AFTER));
        assert_eq!(states(&b), Vec::<String>::new(), "not seen before 5 s");
        r.prompts(1, &[prompt("x", 10_100)]);
        r.tick(t0 + NOT_SEEN_AFTER);
        assert_eq!(states(&b), ["m1 delivered", "m2 not_seen"]);
        r.tick(t0 + NOT_SEEN_AFTER + Duration::from_secs(1));
        assert_eq!(states(&b), Vec::<String>::new(), "not seen said twice");
        r.prompts(1, &[prompt("x", 16_000)]);
        assert_eq!(states(&b), ["m2 delivered"]);
        assert_eq!(r.tick(t0 + FORGET_AFTER), None, "kept past FORGET_AFTER");
        assert_eq!(r.pending(), 0);
    }

    /// A connection gone: its receipts are forgotten, never sent. "Changes asked" since a time.
    #[test]
    fn a_gone_connection_drops_its_receipts_and_asked_is_kept() {
        let r = Receipts::new();
        let b = Arc::new(Backlog::new(1 << 20, 1));
        let t0 = Instant::now();
        r.sent_at("m1", 3, prompt_hash("x"), false, &b, t0, 10_000);
        b.finish();
        assert_eq!(r.tick(t0), None);
        assert!(r.asked_since(3, Some(10_000)) && r.asked_since(3, None));
        assert!(!r.asked_since(3, Some(10_001)) && !r.asked_since(4, None));
    }
}
