//! The trigger feed (the phone companion plan, §2.8; Task 3): a tab's **Done**, **Needs you** and
//! **Failed**, from the settled facts the composer and the timeline already use. Shared by ntfy,
//! the webhook ([`super::Push`]) and `watch_triggers` clients (the phone companion, later).
//!
//! - **Done:** its settled phase goes from Working to Idle (a turn ended). Idle with no Working
//!   before it raises nothing (the desktop's `status.ts` agrees: `before === 'working'`). While
//!   agents it sent out still work it is held until the last of them is over ([`Feed::busy`]), and
//!   dropped if the tab goes on by itself meanwhile: that turn's end is the one told.
//! - **Needs you:** settled Needs you for [`NEEDS_YOU_AFTER`] (B2.4), unanswered: any other phase
//!   in between starts the wait again. The in-window toast covers the first minute.
//! - **Failed:** its process exits with a non-zero code, unless Kaava ended it (a Kill, a close, the
//!   supervisor's stop: [`Feed::killed`]). A clean exit raises nothing.
//!
//! **Cost while nobody listens (gate N5):** [`TriggerHub`] does nothing at all until a sink is
//! added: one atomic load per settled change, no state, no timer. The 60 s wait is a tokio timer
//! armed only for a tab that needs you while a sink listens.

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use kaava_ipc::{SessionId, TriggerKind, push::Trigger};

use crate::agents::Phase;

/// B2.4: Needs you is sent once it has waited this long.
pub const NEEDS_YOU_AFTER: Duration = Duration::from_secs(60);
/// The same while nobody is at the PC to see it (Kaava Remote; the user, 2026-12-21).
pub const NEEDS_YOU_AWAY: Duration = Duration::from_secs(5);
/// The PC unused for this long: nobody is at it.
pub const AWAY: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Default)]
struct Track {
    phase: Option<Phase>,
    /// The current Needs you's number (each new one is another), and when it is due (Unix ms).
    needs: Option<(u64, u64)>,
    killed: bool,
    /// Its turn ended while agents it sent out still worked: Done, once they are over.
    held: bool,
}

/// What a settled change asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Step {
    pub fire: Option<TriggerKind>,
    /// Ask [`Feed::due`] with this number at this time (Unix ms).
    pub arm: Option<(u64, u64)>,
}

/// The pure feed: every call is given the time.
#[derive(Debug, Default)]
pub struct Feed {
    tracks: HashMap<SessionId, Track>,
    /// Tabs with agents they sent out at work: told only as that changes, so kept while nobody
    /// listens too.
    busy: HashSet<SessionId>,
    seq: u64,
    /// Nobody is at the PC: [`NEEDS_YOU_AWAY`] is the wait.
    pub away: bool,
}

impl Feed {
    /// Tab `id`'s phase as it stands, taken in without raising anything (a feed that starts while
    /// tabs are already working or waiting).
    pub fn seed(&mut self, id: SessionId, phase: Option<Phase>, now: u64) -> Step {
        let due = self.wait_from(now);
        let t = self.tracks.entry(id).or_default();
        t.phase = phase;
        if phase == Some(Phase::NeedsYou) {
            self.seq += 1;
            t.needs = Some((self.seq, due));
            return Step { fire: None, arm: Some((self.seq, due)) };
        }
        Step::default()
    }

    /// Tab `id`'s settled phase is `phase` at `now`.
    pub fn phase(&mut self, id: SessionId, phase: Option<Phase>, now: u64) -> Step {
        let due = self.wait_from(now);
        let t = self.tracks.entry(id).or_default();
        let was = t.phase;
        if was == phase || t.killed {
            return Step::default();
        }
        t.phase = phase;
        let mut step = Step::default();
        if phase == Some(Phase::NeedsYou) {
            self.seq += 1;
            t.needs = Some((self.seq, due));
            step.arm = Some((self.seq, due));
        } else {
            t.needs = None;
        }
        let ended = was == Some(Phase::Working) && phase == Some(Phase::Idle);
        t.held = ended && self.busy.contains(&id);
        if ended && !t.held {
            step.fire = Some(TriggerKind::Done);
        }
        step
    }

    /// Whether agents that tab `id` sent out work now. With the last one over: the Done held for them.
    pub fn busy(&mut self, id: SessionId, busy: bool) -> Option<TriggerKind> {
        if busy {
            self.busy.insert(id);
            return None;
        }
        self.busy.remove(&id);
        let t = self.tracks.get_mut(&id)?;
        (std::mem::take(&mut t.held) && !t.killed).then_some(TriggerKind::Done)
    }

    /// The wait numbered `seq` for tab `id` is up at `now`: Needs you, if it is still that wait and
    /// it has lasted its time. Once only.
    pub fn due(&mut self, id: SessionId, seq: u64, now: u64) -> Option<TriggerKind> {
        let t = self.tracks.get_mut(&id)?;
        match t.needs {
            Some((s, due)) if s == seq && !t.killed && now >= due => {
                t.needs = None;
                Some(TriggerKind::NeedsYou)
            }
            _ => None,
        }
    }

    fn wait_from(&self, now: u64) -> u64 {
        now + if self.away { NEEDS_YOU_AWAY } else { NEEDS_YOU_AFTER }.as_millis() as u64
    }

    /// Kaava is ending tab `id` (a Kill, a close, a stop): its exit raises nothing.
    pub fn killed(&mut self, id: SessionId) {
        let t = self.tracks.entry(id).or_default();
        t.killed = true;
        t.needs = None;
    }

    /// Tab `id`'s process exited with `code`.
    pub fn exit(&mut self, id: SessionId, code: Option<u32>) -> Option<TriggerKind> {
        self.busy.remove(&id);
        let t = self.tracks.remove(&id).unwrap_or_default();
        (!t.killed && code.is_some_and(|c| c != 0)).then_some(TriggerKind::Failed)
    }

    pub fn removed(&mut self, id: SessionId) {
        self.busy.remove(&id);
        self.tracks.remove(&id);
    }

    /// Tabs tracked (tests).
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
    }
}

/// Where triggers go. Returns false once it is gone (its connection closed): it is dropped.
pub type Sink = Arc<dyn Fn(Trigger) -> bool + Send + Sync>;

struct Inner {
    feed: Feed,
    sinks: Vec<(u64, Sink)>,
    next: u64,
    timers: Option<tokio::runtime::Handle>,
    /// The 60 s waits armed: aborted when the last sink goes, so off leaves no timer.
    waits: Vec<tokio::task::AbortHandle>,
    /// Says how long the PC has been unused, while someone away may be told (else: at the PC).
    idle: Option<fn() -> Duration>,
}

/// The feed and its sinks, for the session manager: told each settled change, exit and kill.
pub struct TriggerHub {
    active: AtomicBool,
    inner: Mutex<Inner>,
    me: std::sync::Weak<TriggerHub>,
}

impl TriggerHub {
    pub fn new() -> Arc<Self> {
        Arc::new_cyclic(|me| TriggerHub { active: AtomicBool::new(false), inner: Mutex::new(Inner { feed: Feed::default(), sinks: Vec::new(), next: 1, timers: None, waits: Vec::new(), idle: None }), me: me.clone() })
    }

    /// From now on a Needs you is told sooner while `idle` says nobody is at the PC (`None`: never).
    pub fn set_idle(&self, idle: Option<fn() -> Duration>) {
        self.lock().idle = idle;
    }

    /// Whether any sink listens (the one check made while nobody does).
    pub fn active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds `sink`, with `seed` (each tab's phase now, taken in silently); its token. Called inside
    /// a tokio runtime (the 60 s waits are its timers). The caller holds the sessions' lock, so no
    /// change is missed between the seed and the first one told.
    pub fn add(&self, sink: Sink, seed: &[(SessionId, Option<Phase>)], now: u64) -> u64 {
        let mut g = self.lock();
        if g.sinks.is_empty() {
            g.feed.clear();
            g.timers = tokio::runtime::Handle::try_current().ok();
            for (id, p) in seed {
                let step = g.feed.seed(*id, *p, now);
                self.arm(&mut g, *id, step, now);
            }
        }
        let token = g.next;
        g.next += 1;
        g.sinks.push((token, sink));
        self.active.store(true, Ordering::SeqCst);
        token
    }

    /// Removes sink `token`; with none left, the feed forgets everything (no state while off).
    pub fn remove(&self, token: u64) {
        let mut g = self.lock();
        g.sinks.retain(|(t, _)| *t != token);
        if g.sinks.is_empty() {
            self.active.store(false, Ordering::SeqCst);
            g.feed.clear();
            g.timers = None;
            for w in g.waits.drain(..) {
                w.abort();
            }
        }
    }

    /// How many sinks listen (tests).
    pub fn sinks(&self) -> usize {
        self.lock().sinks.len()
    }

    /// Tabs tracked (tests: 0 while nobody listens).
    pub fn tracked(&self) -> usize {
        self.lock().feed.len()
    }

    /// Waits armed and not yet over (tests: none once the last sink has gone).
    pub fn waits(&self) -> usize {
        self.lock().waits.iter().filter(|w| !w.is_finished()).count()
    }

    fn arm(&self, g: &mut Inner, id: SessionId, step: Step, now: u64) {
        let (Some((seq, at)), Some(rt)) = (step.arm, &g.timers) else { return };
        let me = self.me.clone();
        let wait = Duration::from_millis(at.saturating_sub(now));
        g.waits.retain(|w| !w.is_finished());
        let task = rt.spawn(async move {
            tokio::time::sleep(wait).await;
            if let Some(h) = me.upgrade() {
                h.due(id, seq, crate::agents::clock::now_ms().max(at));
            }
        });
        g.waits.push(task.abort_handle());
    }

    fn tell(&self, g: &mut Inner, t: Trigger) {
        g.sinks.retain(|(_, s)| s(t));
        if g.sinks.is_empty() {
            self.active.store(false, Ordering::SeqCst);
            g.feed.clear();
        }
    }

    /// Tab `id`'s settled phase is `phase` (`sessions` locked).
    pub fn phase(&self, id: SessionId, phase: Option<Phase>, now: u64) {
        if !self.active() {
            return;
        }
        let mut g = self.lock();
        g.feed.away = phase == Some(Phase::NeedsYou) && g.idle.is_some_and(|idle| idle() >= AWAY);
        let step = g.feed.phase(id, phase, now);
        self.arm(&mut g, id, step, now);
        if let Some(kind) = step.fire {
            self.tell(&mut g, Trigger { session_id: id, kind, at: now });
        }
    }

    /// Whether agents that tab `id` sent out work now.
    pub fn busy(&self, id: SessionId, busy: bool, now: u64) {
        let mut g = self.lock();
        if let Some(kind) = g.feed.busy(id, busy) {
            self.tell(&mut g, Trigger { session_id: id, kind, at: now });
        }
    }

    /// A 60 s wait is up.
    pub fn due(&self, id: SessionId, seq: u64, now: u64) {
        if !self.active() {
            return;
        }
        let mut g = self.lock();
        if let Some(kind) = g.feed.due(id, seq, now) {
            self.tell(&mut g, Trigger { session_id: id, kind, at: now });
        }
    }

    /// Kaava is ending tab `id`.
    pub fn killed(&self, id: SessionId) {
        if self.active() {
            self.lock().feed.killed(id);
        }
    }

    /// Tab `id` exited with `code` at `now`.
    pub fn exit(&self, id: SessionId, code: Option<u32>, now: u64) {
        let mut g = self.lock();
        if g.sinks.is_empty() {
            g.feed.busy.remove(&id);
            return;
        }
        if let Some(kind) = g.feed.exit(id, code) {
            self.tell(&mut g, Trigger { session_id: id, kind, at: now });
        }
    }

    pub fn removed(&self, id: SessionId) {
        if self.active() {
            self.lock().feed.removed(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_795_700_000_000;
    const MIN: u64 = 60_000;
    use Phase::*;

    #[test]
    fn done_is_working_then_idle_and_nothing_else() {
        let mut f = Feed::default();
        assert_eq!(f.phase(1, Some(Idle), T0).fire, None, "the first idle is no turn end");
        assert_eq!(f.phase(1, Some(Working), T0 + 1).fire, None);
        assert_eq!(f.phase(1, Some(Working), T0 + 2).fire, None, "the same phase again: nothing");
        assert_eq!(f.phase(1, Some(Idle), T0 + 3).fire, Some(TriggerKind::Done));
        assert_eq!(f.phase(1, Some(Idle), T0 + 4).fire, None);
        assert_eq!(f.phase(1, Some(NeedsYou), T0 + 5).fire, None);
        assert_eq!(f.phase(1, Some(Idle), T0 + 6).fire, None, "answered without working: no Done");
        assert_eq!(f.phase(1, None, T0 + 7).fire, None);
        assert_eq!(f.phase(1, Some(Idle), T0 + 8).fire, None, "nothing known, then idle: no Done");
    }

    /// Done is told once the agents a tab sent out are over too, and only once.
    #[test]
    fn done_waits_for_the_agents_a_tab_sent_out() {
        let mut f = Feed::default();
        f.phase(1, Some(Working), T0);
        assert_eq!(f.busy(1, true), None);
        assert_eq!(f.phase(1, Some(Idle), T0 + 1).fire, None, "one still works");
        assert_eq!(f.busy(1, false), Some(TriggerKind::Done));
        assert_eq!(f.busy(1, false), None, "once");
        // Woken by what came back: only that turn's end is told.
        f.phase(1, Some(Working), T0 + 2);
        f.busy(1, true);
        f.phase(1, Some(Idle), T0 + 3);
        f.phase(1, Some(Working), T0 + 4);
        assert_eq!(f.busy(1, false), None, "it went on by itself");
        assert_eq!(f.phase(1, Some(Idle), T0 + 5).fire, Some(TriggerKind::Done));
        // Another tab's agents hold nothing here; a killed tab tells nothing.
        f.busy(2, true);
        f.phase(1, Some(Working), T0 + 6);
        assert_eq!(f.phase(1, Some(Idle), T0 + 7).fire, Some(TriggerKind::Done));
        f.phase(2, Some(Working), T0);
        f.phase(2, Some(Idle), T0 + 1);
        f.killed(2);
        assert_eq!(f.busy(2, false), None);
    }

    #[test]
    fn needs_you_after_60_s_and_not_1_ms_sooner() {
        let mut f = Feed::default();
        f.phase(1, Some(Working), T0);
        let step = f.phase(1, Some(NeedsYou), T0 + 10);
        assert_eq!(step, Step { fire: None, arm: Some((1, T0 + 10 + MIN)) });
        let (seq, at) = step.arm.unwrap();
        assert_eq!(f.due(1, seq, at - 1), None, "1 ms short");
        assert_eq!(f.due(1, seq, at), Some(TriggerKind::NeedsYou), "at 60 s");
        assert_eq!(f.due(1, seq, at + 1), None, "once only");
    }

    #[test]
    fn an_answered_needs_you_starts_its_wait_again() {
        let mut f = Feed::default();
        let first = f.phase(1, Some(NeedsYou), T0).arm.unwrap();
        f.phase(1, Some(Working), T0 + 30_000);
        assert_eq!(f.due(1, first.0, first.1), None, "answered within the minute");
        let second = f.phase(1, Some(NeedsYou), T0 + 40_000).arm.unwrap();
        assert_ne!(first.0, second.0);
        assert_eq!(f.due(1, first.0, second.1), None, "the old wait's timer");
        assert_eq!(f.due(1, second.0, second.1), Some(TriggerKind::NeedsYou));
        assert_eq!(f.due(2, second.0, second.1), None, "another tab");
    }

    #[test]
    fn failed_is_a_non_zero_exit_kaava_did_not_cause() {
        let mut f = Feed::default();
        f.phase(1, Some(Working), T0);
        assert_eq!(f.exit(1, Some(1)), Some(TriggerKind::Failed));
        assert_eq!(f.exit(2, Some(0)), None, "a clean exit");
        assert_eq!(f.exit(3, None), None, "no code");
        f.phase(4, Some(Working), T0);
        f.killed(4);
        assert_eq!(f.phase(4, Some(Idle), T0 + 1).fire, None, "a killed tab's last idle");
        assert_eq!(f.exit(4, Some(1)), None, "a killed tab raises nothing");
        assert!(f.is_empty(), "an exit forgets the tab");
        let arm = f.phase(5, Some(NeedsYou), T0).arm.unwrap();
        f.killed(5);
        assert_eq!(f.due(5, arm.0, arm.1), None, "a killed tab's wait");
    }

    #[test]
    fn a_seeded_phase_raises_nothing_but_counts_as_before() {
        let mut f = Feed::default();
        assert_eq!(f.seed(1, Some(Working), T0), Step::default());
        assert_eq!(f.phase(1, Some(Idle), T0 + 1).fire, Some(TriggerKind::Done), "working when the feed started");
        let arm = f.seed(2, Some(NeedsYou), T0).arm.unwrap();
        assert_eq!(f.due(2, arm.0, T0 + MIN), Some(TriggerKind::NeedsYou), "waiting when it started: its 60 s from then");
    }

    /// The parity with the desktop's `status.ts` (`fixtures/trigger_parity.json`; the TS side is
    /// `src/state/triggerParity.test.ts`): the same cases, the same triggers at the same moments.
    #[test]
    fn the_feed_agrees_with_the_desktops_status_model() {
        let raw: serde_json::Value = serde_json::from_str(include_str!("../../../kaava-ipc/fixtures/trigger_parity.json")).unwrap();
        let cases = raw["cases"].as_array().unwrap();
        assert!(cases.len() >= 9);
        for c in cases {
            let mut f = Feed::default();
            let mut armed: Vec<(u64, u64)> = Vec::new();
            let mut got: Vec<(u64, &str)> = Vec::new();
            let name = |k: TriggerKind| match k {
                TriggerKind::Done => "done",
                TriggerKind::NeedsYou => "needs_you",
                TriggerKind::Failed => "failed",
                TriggerKind::Unknown => "unknown",
            };
            let fire = |f: &mut Feed, armed: &mut Vec<(u64, u64)>, got: &mut Vec<(u64, &str)>, until: u64| {
                armed.retain(|(seq, at)| {
                    if *at > until {
                        return true;
                    }
                    if let Some(k) = f.due(1, *seq, *at) {
                        got.push((*at, name(k)));
                    }
                    false
                });
            };
            for e in c["events"].as_array().unwrap() {
                let at = e["at"].as_u64().unwrap();
                fire(&mut f, &mut armed, &mut got, at.saturating_sub(1));
                if let Some(p) = e["phase"].as_str() {
                    let phase = match p {
                        "working" => Phase::Working,
                        "idle" => Phase::Idle,
                        "needsYou" => Phase::NeedsYou,
                        other => panic!("{other}"),
                    };
                    let step = f.phase(1, Some(phase), at);
                    armed.extend(step.arm);
                    if let Some(k) = step.fire {
                        got.push((at, name(k)));
                    }
                } else if e["kill"].as_bool() == Some(true) {
                    f.killed(1);
                } else if let Some(code) = e["exit"].as_u64()
                    && let Some(k) = f.exit(1, Some(code as u32))
                {
                    got.push((at, name(k)));
                }
            }
            fire(&mut f, &mut armed, &mut got, u64::MAX);
            let want: Vec<(u64, &str)> = c["triggers"].as_array().unwrap().iter().map(|t| (t["at"].as_u64().unwrap(), t["kind"].as_str().unwrap())).collect();
            assert_eq!(got, want, "{}", c["name"]);
        }
    }

    fn collect(hub: &TriggerHub) -> (Arc<Mutex<Vec<Trigger>>>, u64) {
        let got: Arc<Mutex<Vec<Trigger>>> = Arc::default();
        let g = Arc::clone(&got);
        let token = hub.add(
            Arc::new(move |t| {
                g.lock().unwrap().push(t);
                true
            }),
            &[],
            T0,
        );
        (got, token)
    }

    /// N5: nobody listening, the hub keeps nothing and arms nothing; a sink gone empties it.
    #[test]
    fn the_hub_does_nothing_while_nobody_listens() {
        let hub = TriggerHub::new();
        for i in 0..100 {
            hub.phase(1, Some(if i % 2 == 0 { Working } else { Idle }), T0 + i);
        }
        hub.exit(1, Some(1), T0);
        assert_eq!((hub.active(), hub.tracked(), hub.sinks()), (false, 0, 0));
        let (got, token) = collect(&hub);
        hub.phase(1, Some(Working), T0 + 1);
        hub.phase(1, Some(Idle), T0 + 2);
        hub.phase(2, Some(Working), T0 + 3);
        hub.killed(2);
        hub.exit(2, Some(1), T0 + 4);
        hub.phase(3, Some(Working), T0 + 3);
        hub.exit(3, Some(7), T0 + 5);
        assert_eq!(*got.lock().unwrap(), vec![Trigger { session_id: 1, kind: TriggerKind::Done, at: T0 + 2 }, Trigger { session_id: 3, kind: TriggerKind::Failed, at: T0 + 5 }]);
        assert_eq!(hub.tracked(), 1);
        hub.remove(token);
        assert_eq!((hub.active(), hub.tracked(), hub.sinks()), (false, 0, 0), "off: nothing kept");
        hub.phase(1, Some(Working), T0 + 6);
        hub.phase(1, Some(Idle), T0 + 7);
        assert_eq!(got.lock().unwrap().len(), 2);
        // A sink that says it is gone is dropped, and the hub goes quiet again.
        hub.add(Arc::new(|_| false), &[], T0);
        hub.phase(4, Some(Working), T0);
        hub.phase(4, Some(Idle), T0 + 1);
        assert_eq!((hub.active(), hub.sinks()), (false, 0));
    }

    /// The 60 s wait is a timer of the runtime the sink was added in.
    #[tokio::test(start_paused = true)]
    async fn the_hubs_wait_fires_needs_you_on_its_timer() {
        let hub = TriggerHub::new();
        let (got, _t) = collect(&hub);
        let now = crate::agents::clock::now_ms();
        hub.phase(9, Some(NeedsYou), now);
        tokio::time::sleep(NEEDS_YOU_AFTER - Duration::from_millis(5)).await;
        assert!(got.lock().unwrap().is_empty(), "before 60 s");
        tokio::time::sleep(Duration::from_millis(10)).await;
        let kinds: Vec<_> = got.lock().unwrap().iter().map(|t| (t.session_id, t.kind)).collect();
        assert_eq!(kinds, vec![(9, TriggerKind::NeedsYou)]);
    }

    /// Nobody at the PC for five minutes: 5 s, not 60. Somebody there a moment ago: 60 as ever.
    #[tokio::test(start_paused = true)]
    async fn needs_you_is_told_sooner_while_nobody_is_at_the_pc() {
        let hub = TriggerHub::new();
        let (got, _t) = collect(&hub);
        hub.set_idle(Some(|| AWAY));
        hub.phase(1, Some(NeedsYou), crate::agents::clock::now_ms());
        tokio::time::sleep(NEEDS_YOU_AWAY - Duration::from_millis(5)).await;
        assert!(got.lock().unwrap().is_empty());
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert_eq!(got.lock().unwrap().len(), 1);
        hub.set_idle(Some(|| AWAY - Duration::from_millis(1)));
        hub.phase(2, Some(NeedsYou), crate::agents::clock::now_ms());
        tokio::time::sleep(NEEDS_YOU_AWAY * 2).await;
        assert_eq!(got.lock().unwrap().len(), 1, "somebody is at the PC");
        tokio::time::sleep(NEEDS_YOU_AFTER).await;
        assert_eq!(got.lock().unwrap().len(), 2);
    }

    /// N5: a wait armed when the last sink goes is aborted: off leaves no timer.
    #[tokio::test(start_paused = true)]
    async fn off_aborts_the_waits() {
        let hub = TriggerHub::new();
        let (got, token) = collect(&hub);
        hub.phase(9, Some(NeedsYou), crate::agents::clock::now_ms());
        tokio::task::yield_now().await;
        assert_eq!(hub.waits(), 1);
        hub.remove(token);
        tokio::task::yield_now().await;
        assert_eq!(hub.waits(), 0, "a timer outlived the last sink");
        tokio::time::sleep(NEEDS_YOU_AFTER * 2).await;
        assert!(got.lock().unwrap().is_empty());
    }
}
