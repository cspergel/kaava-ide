//! Result cards' hub (`kaava_ipc::cards`): when an agent has ended, its transcript is read once, on one
//! worker thread ([`crate::agents::claude::cards`]), and its card goes to every connection that sent
//! `watch_cards`. Until one does, nothing is read. Cards live in memory, by tab and agent: after a
//! restart they are made again from the transcripts, as the tab is followed again.
//!
//! **A tab's own agent** (`FEATURE_TURN_CARDS`; its card's `agent` is empty): when it settles from working to
//! idle, its last turn is read back from its transcript's end ([`crate::agents::cards::turn`]), on the same
//! thread. The screen may say idle before the last lines are written: a turn whose end is not there, or that
//! ended before this work began, is read again ([`TRIES`] times), and one read is looked at once more if its
//! file has grown since ([`AGAIN`]). A turn whose end never comes has a card without its closing words; one too
//! long to read has none, and the last one's is forgotten. Work that starts again drops what waits: its own end
//! has its own card.
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use kaava_ipc::{ChildState, ServerMsg, SessionId, SpyState, cards::ResultCard};

use crate::{
    agents::{
        cards::{Turn, turn},
        talk::Kind,
    },
    backlog::Backlog,
};

/// The most cards held (the oldest finished go first).
pub const CARDS_MAX: usize = 400;

/// Where agent `child` of tab `id` writes, and its conversation.
pub type Find = dyn Fn(SessionId, &str) -> Option<(PathBuf, String)> + Send + Sync;

/// Tab `id`'s own conversation, its transcript, and whose it is.
pub type FindTurn = dyn Fn(SessionId) -> Option<(String, PathBuf, Kind)> + Send + Sync;

type Key = (SessionId, String);

/// How often a turn whose end is not written yet is read again, and how long after another.
const TRIES: u32 = 8;
const WAIT: Duration = Duration::from_millis(400);
/// The first read after the screen settled, and the last look at a file that may have grown.
const SOON: Duration = Duration::from_millis(150);
const AGAIN: Duration = Duration::from_millis(1500);
/// A turn that ended this long before its work was seen to begin may still be it: the screen settles late.
const LATE_MS: u64 = 2000;

/// A tab's own turn to be read.
struct Due {
    at: Instant,
    /// Told apart from one asked for later: a read that is not the newest is dropped.
    asked: u64,
    tries: u32,
    /// When its work was seen to begin (Unix ms); none for a tab found idle.
    began: Option<u64>,
    /// Its card is made; this is the last look, for a file longer than this.
    read: Option<u64>,
}

#[derive(Default)]
struct Book {
    cards: BTreeMap<Key, ResultCard>,
    /// Read, or waiting to be: by the time each finished (one that goes on and finishes again is read
    /// again).
    taken: BTreeMap<Key, u64>,
    jobs: VecDeque<ResultCard>,
    turns: BTreeMap<SessionId, Due>,
    asked: u64,
    /// The tabs whose own agent works, since when.
    busy: BTreeMap<SessionId, u64>,
    /// And those at their prompt.
    idle: BTreeSet<SessionId>,
    /// The conversation each tab's own card is of.
    of: BTreeMap<SessionId, String>,
    working: bool,
    watchers: Vec<Arc<Backlog>>,
}

pub struct CardHub {
    me: Weak<CardHub>,
    book: Mutex<Book>,
    find: Box<Find>,
    find_turn: Box<FindTurn>,
}

impl CardHub {
    pub fn new(find: Box<Find>, find_turn: Box<FindTurn>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self { me: me.clone(), book: Mutex::default(), find, find_turn })
    }

    /// Tab `id`'s own agent settled in `phase` (`None`: none is in it), at `now` (Unix ms). Told with the
    /// session map locked: nothing is read here.
    pub fn phase(&self, id: SessionId, phase: Option<crate::agents::Phase>, now: u64) {
        use crate::agents::Phase;
        let watched = self.wanted();
        let mut b = self.lock();
        if phase == Some(Phase::Idle) {
            b.idle.insert(id);
        } else {
            b.idle.remove(&id);
        }
        match phase {
            Some(Phase::Working) => {
                b.busy.entry(id).or_insert(now);
                b.turns.remove(&id);
            }
            Some(Phase::Idle) => {
                match b.busy.remove(&id) {
                    Some(began) if watched => self.ask(&mut b, id, Some(began)),
                    // What there is, is of a turn before: read when someone watches again.
                    Some(_) => {
                        b.cards.remove(&(id, String::new()));
                    }
                    // A tab brought back, at its prompt.
                    None if watched => self.ask_first(&mut b, id),
                    None => {}
                }
            }
            Some(Phase::NeedsYou) => {}
            None => {
                b.busy.remove(&id);
            }
        }
    }

    /// Tab `id` is idle, and someone began to watch: its last turn is read, if it has no card.
    pub fn idle(&self, id: SessionId) {
        self.ask_first(&mut self.lock(), id);
    }

    fn ask_first(&self, b: &mut Book, id: SessionId) {
        if !b.cards.contains_key(&(id, String::new())) && !b.turns.contains_key(&id) {
            self.ask(b, id, None);
        }
    }

    /// Tab `id`'s conversation is `conv` now: the card of another is not its last turn's. One at its prompt
    /// (a tab brought back) has its last turn read, if someone watches.
    pub fn linked(&self, id: SessionId, conv: &str) {
        let watched = self.wanted();
        let mut b = self.lock();
        if b.of.get(&id).is_some_and(|c| c != conv) {
            b.of.remove(&id);
            b.cards.remove(&(id, String::new()));
        }
        if watched && b.idle.contains(&id) {
            self.ask_first(&mut b, id);
        }
    }

    fn ask(&self, b: &mut Book, id: SessionId, began: Option<u64>) {
        b.asked += 1;
        let due = Due { at: Instant::now() + SOON, asked: b.asked, tries: 0, began, read: None };
        b.turns.insert(id, due);
        self.start(b);
    }

    fn start(&self, b: &mut Book) {
        if !b.working {
            let me = self.me.clone();
            b.working = std::thread::Builder::new().name("result-cards".into()).spawn(move || work(&me)).is_ok();
        }
    }

    /// Reads tab `id`'s last turn, as asked for by `asked`.
    fn read_turn(&self, id: SessionId, asked: u64, began: Option<u64>, tries: u32, read: Option<u64>) {
        let found = (self.find_turn)(id);
        if let Some(was) = read {
            let same = found.as_ref().is_none_or(|(_, path, _)| std::fs::metadata(path).is_ok_and(|m| m.len() == was));
            if same {
                self.lock().turns.remove(&id);
                return;
            }
        }
        // `Err`: not there (yet), `Ok(None)`: no turn, or too long a one.
        let got = found.map(|(conv, path, kind)| (turn(&path, kind, &conv), conv));
        let whole = matches!(&got, Some((Ok(Some(t)), _)) if t.ended && began.is_none_or(|b| t.card.finished_at + LATE_MS >= b));
        let mut b = self.lock();
        let Some(due) = b.turns.get_mut(&id).filter(|d| d.asked == asked) else { return };
        if !whole && tries < TRIES {
            (due.at, due.tries) = (Instant::now() + WAIT, tries + 1);
            return;
        }
        let key = (id, String::new());
        let Some((Ok(Some(Turn { card, len, .. })), conv)) = got else {
            b.turns.remove(&id);
            b.cards.remove(&key);
            b.of.remove(&id);
            return;
        };
        (due.at, due.tries, due.read) = (Instant::now() + AGAIN, TRIES, Some(len));
        let card = ResultCard { session_id: id, ..card };
        // The last look's, when what was added changes nothing.
        if read.is_some() && b.cards.get(&key) == Some(&card) {
            return;
        }
        b.of.insert(id, conv);
        self.put(b, card);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether anyone watches (else nothing is read).
    pub fn wanted(&self) -> bool {
        let mut b = self.lock();
        b.watchers.retain(|w| !w.is_finished());
        !b.watchers.is_empty()
    }

    /// `watch_cards`: every card now, then each one made. The caller then tells it every tab's state
    /// ([`Self::spy`]): what ended before anyone watched is read.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        let mut b = self.lock();
        for c in b.cards.values() {
            backlog.send(ServerMsg::Card(Box::new(c.clone())));
        }
        b.watchers.push(Arc::clone(backlog));
    }

    /// Tab `id`'s state: its agents that have ended and have no card yet are read.
    pub fn spy(&self, id: SessionId, state: &SpyState) {
        if !self.wanted() {
            return;
        }
        let mut b = self.lock();
        for c in &state.children {
            let failed = match c.state {
                ChildState::Done => false,
                ChildState::Failed | ChildState::Lost => true,
                _ => continue,
            };
            let (key, at) = ((id, c.id.clone()), c.finished_at.unwrap_or(0));
            if b.taken.get(&key) == Some(&at) {
                continue;
            }
            b.taken.insert(key, at);
            b.jobs.push_back(ResultCard { session_id: id, agent: c.id.clone(), name: c.name.clone(), failed, started_at: c.started_at, finished_at: at, ..ResultCard::default() });
        }
        if !b.jobs.is_empty() {
            self.start(&mut b);
        }
    }

    /// Tab `id` has gone: its cards go with it.
    pub fn gone(&self, id: SessionId) {
        let mut b = self.lock();
        b.cards.retain(|k, _| k.0 != id);
        b.taken.retain(|k, _| k.0 != id);
        b.jobs.retain(|c| c.session_id != id);
        b.turns.remove(&id);
        b.busy.remove(&id);
        b.idle.remove(&id);
        b.of.remove(&id);
    }

    fn made(&self, card: ResultCard) {
        let b = self.lock();
        let key = (card.session_id, card.agent.clone());
        // Closed while it was read.
        if b.taken.get(&key) != Some(&card.finished_at) {
            return;
        }
        self.put(b, card);
    }

    fn put(&self, mut b: std::sync::MutexGuard<'_, Book>, card: ResultCard) {
        let key = (card.session_id, card.agent.clone());
        b.watchers.retain(|w| w.send(ServerMsg::Card(Box::new(card.clone()))));
        b.cards.insert(key, card);
        while b.cards.len() > CARDS_MAX {
            let Some(oldest) = b.cards.iter().min_by_key(|(_, c)| c.finished_at).map(|(k, _)| k.clone()) else { break };
            b.cards.remove(&oldest);
        }
    }
}

/// What the worker does next.
enum Next {
    Child(ResultCard),
    Turn(SessionId, u64, Option<u64>, u32, Option<u64>),
    Wait(Duration),
}

/// One transcript at a time, until none waits.
fn work(me: &Weak<CardHub>) {
    loop {
        let Some(hub) = me.upgrade() else { return };
        let job = {
            let mut b = hub.lock();
            let now = Instant::now();
            if let Some(j) = b.jobs.pop_front() {
                Next::Child(j)
            } else if let Some((id, d)) = b.turns.iter().min_by_key(|(_, d)| d.at) {
                if d.at <= now { Next::Turn(*id, d.asked, d.began, d.tries, d.read) } else { Next::Wait((d.at - now).min(Duration::from_millis(50))) }
            } else {
                b.working = false;
                return;
            }
        };
        let job = match job {
            Next::Child(j) => j,
            Next::Turn(id, asked, began, tries, read) => {
                hub.read_turn(id, asked, began, tries, read);
                continue;
            }
            Next::Wait(d) => {
                drop(hub);
                std::thread::sleep(d);
                continue;
            }
        };
        let Some((path, conversation)) = (hub.find)(job.session_id, &job.agent) else { continue };
        if let Some(c) = crate::agents::claude::cards::read(&path, &conversation, job.failed) {
            hub.made(ResultCard { session_id: job.session_id, agent: job.agent, name: job.name, started_at: job.started_at, finished_at: job.finished_at, ..c });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use kaava_ipc::{Child, ChildKind, cards::Badge};

    use super::*;

    fn child(id: &str, state: ChildState, finished_at: Option<u64>) -> Child {
        Child { id: id.into(), kind: ChildKind::Subagent, name: format!("agent {id}"), agent_type: None, model: None, effort: None, goal: None, state, started_at: 5, finished_at, tools: 1, last_tool: None, depth: 1, parent: None, branch: None, has_result: false, tokens: None, files_n: None }
    }

    fn state(children: Vec<Child>) -> SpyState {
        SpyState { children, ..SpyState::default() }
    }

    fn until(what: &str, f: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn an_ended_agent_is_read_once_when_someone_watches_and_again_if_it_went_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("agent-a.jsonl");
        let say = |t: &str| std::fs::write(&file, format!("{}\n", serde_json::json!({ "type": "assistant", "sessionId": "c", "message": { "content": [{ "type": "text", "text": t }] } }))).unwrap();
        say("First.");
        let (path, reads) = (file.clone(), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        let count = Arc::clone(&reads);
        let hub = CardHub::new(
            Box::new(move |_, _| {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some((path.clone(), "c".into()))
            }),
            Box::new(|_| None),
        );
        let reads = || reads.load(std::sync::atomic::Ordering::SeqCst);
        let card = |hub: &CardHub| hub.lock().cards.get(&(1, "a".into())).cloned();
        let done = state(vec![child("a", ChildState::Done, Some(9)), child("b", ChildState::Working, None)]);
        hub.spy(1, &done);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(reads(), 0, "no one watches: nothing is read");

        let watcher = Arc::new(Backlog::new(1 << 20, 1));
        hub.watch(&watcher);
        hub.spy(1, &done);
        hub.spy(1, &done);
        until("its card", || card(&hub).is_some());
        let c = card(&hub).unwrap();
        assert_eq!((c.name.as_str(), c.report.as_deref(), c.started_at, c.finished_at, c.badge), ("agent a", Some("First."), 5, 9, Badge::None));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(reads(), 1, "once, and never the one still working");
        // Sent another message, it went on and finished again.
        say("Second.");
        hub.spy(1, &state(vec![child("a", ChildState::Working, None)]));
        hub.spy(1, &state(vec![child("a", ChildState::Done, Some(20))]));
        until("its new card", || card(&hub).is_some_and(|c| c.report.as_deref() == Some("Second.")));
        assert_eq!(reads(), 2);
        hub.gone(1);
        assert!(card(&hub).is_none());
    }

    /// A turn of Claude's: asked at `at`, and answered at `end` if it is over.
    fn turn_lines(ask: &str, at: u64, end: Option<(&str, u64)>) -> String {
        let iso = crate::agents::clock::iso;
        let mut s = format!("{}\n", serde_json::json!({ "type": "user", "sessionId": "c", "timestamp": iso(at), "message": { "content": ask } }));
        if let Some((text, end)) = end {
            s += &format!("{}\n", serde_json::json!({ "type": "assistant", "sessionId": "c", "timestamp": iso(end), "message": { "stop_reason": "end_turn", "content": [{ "type": "text", "text": text }] } }));
        }
        s
    }

    struct Own {
        _dir: tempfile::TempDir,
        file: PathBuf,
        hub: Arc<CardHub>,
        reads: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Own {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let (file, reads) = (dir.path().join("c.jsonl"), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
            let (path, count) = (file.clone(), Arc::clone(&reads));
            let find = move |_| {
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(("c".to_owned(), path.clone(), Kind::Claude))
            };
            Self { _dir: dir, file, hub: CardHub::new(Box::new(|_, _| None), Box::new(find)), reads }
        }
        fn add(&self, lines: &str) {
            use std::io::Write;
            std::fs::OpenOptions::new().create(true).append(true).open(&self.file).unwrap().write_all(lines.as_bytes()).unwrap();
        }
        fn watch(&self) -> Arc<Backlog> {
            let w = Arc::new(Backlog::new(1 << 20, 1));
            self.hub.watch(&w);
            w
        }
        fn card(&self) -> Option<ResultCard> {
            self.hub.lock().cards.get(&(1, String::new())).cloned()
        }
        fn says(&self) -> Option<String> {
            self.card()?.report
        }
        fn reads(&self) -> usize {
            self.reads.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    use crate::agents::Phase::{Idle, NeedsYou, Working};
    const T: u64 = 1_798_000_000_000;

    #[test]
    fn a_tabs_own_turn_is_read_when_it_ends_and_its_last_lines_are_waited_for() {
        let o = Own::new();
        let _w = o.watch();
        o.add(&turn_lines("One", T, Some(("First.", T + 9_000))));
        o.hub.phase(1, Some(Working), T);
        o.hub.phase(1, Some(NeedsYou), T + 5_000);
        o.hub.phase(1, Some(Working), T + 6_000);
        std::thread::sleep(SOON * 2);
        assert_eq!(o.reads(), 0, "not while it works");
        o.hub.phase(1, Some(Idle), T + 9_100);
        until("the first", || o.says().as_deref() == Some("First."));
        let c = o.card().unwrap();
        assert_eq!((c.session_id, c.agent.as_str(), c.started_at, c.finished_at), (1, "", T, T + 9_000));

        // The screen says idle before the file has any of the second turn, then only its prompt.
        o.hub.phase(1, Some(Working), T + 20_000);
        assert_eq!(o.says().as_deref(), Some("First."), "the old one stays meanwhile");
        let before = o.reads();
        o.hub.phase(1, Some(Idle), T + 29_000);
        until("a look", || o.reads() > before);
        o.add(&turn_lines("Two", T + 20_000, None));
        let again = o.reads();
        until("another", || o.reads() > again + 1);
        assert_eq!(o.says().as_deref(), Some("First."), "no card of a half written turn, nor the old one as new");
        o.add(&turn_lines("queued", T + 21_000, Some(("Second.", T + 28_000))));
        until("the second", || o.says().as_deref() == Some("Second."));

        // More of it written after it was read.
        o.add(&turn_lines("Three", T + 40_000, Some(("Third.", T + 41_000))));
        until("the last look", || o.says().as_deref() == Some("Third."));
        until("rest", || o.hub.lock().turns.is_empty());
    }

    #[test]
    fn a_turn_whose_end_is_never_written_has_a_card_without_closing_words() {
        let o = Own::new();
        let _w = o.watch();
        o.add(&turn_lines("One", T, None));
        o.hub.phase(1, Some(Working), T);
        o.hub.phase(1, Some(Idle), T + 1_000);
        until("its card", || o.card().is_some());
        assert_eq!((o.says(), o.card().unwrap().badge, o.reads()), (None, Badge::None, 1 + TRIES as usize));
    }

    #[test]
    fn work_that_starts_again_drops_what_waits_and_a_closed_tab_has_none() {
        let o = Own::new();
        let _w = o.watch();
        o.add(&turn_lines("One", T, Some(("First.", T + 1_000))));
        o.hub.phase(1, Some(Working), T);
        o.hub.phase(1, Some(Idle), T + 1_000);
        o.hub.phase(1, Some(Working), T + 1_010);
        std::thread::sleep(SOON * 3);
        assert_eq!((o.card(), o.reads()), (None, 0));
        o.hub.phase(1, Some(Idle), T + 1_020);
        until("its card", || o.card().is_some());
        o.hub.gone(1);
        assert_eq!(o.card(), None);
        std::thread::sleep(SOON * 2);
        assert_eq!(o.card(), None);
    }

    #[test]
    fn nothing_is_read_unwatched_and_a_late_watcher_has_the_last_turn_not_the_one_seen_before() {
        let o = Own::new();
        o.add(&turn_lines("One", T, Some(("First.", T + 1_000))));
        o.hub.phase(1, Some(Working), T);
        o.hub.phase(1, Some(Idle), T + 1_000);
        std::thread::sleep(SOON * 2);
        assert_eq!(o.reads(), 0);
        let w = o.watch();
        o.hub.idle(1);
        until("the first", || o.says().as_deref() == Some("First."));
        // Its window goes; a turn ends; another comes.
        w.finish();
        o.hub.phase(1, Some(Working), T + 10_000);
        o.add(&turn_lines("Two", T + 10_000, Some(("Second.", T + 11_000))));
        o.hub.phase(1, Some(Idle), T + 11_000);
        assert_eq!(o.card(), None, "the old one is not its last turn's");
        let _w = o.watch();
        o.hub.idle(1);
        until("the second", || o.says().as_deref() == Some("Second."));
    }

    #[test]
    fn a_tab_brought_back_is_read_as_its_link_comes_and_another_conversation_drops_the_card() {
        let o = Own::new();
        let _w = o.watch();
        o.add(&turn_lines("One", T, Some(("First.", T + 1_000))));
        o.hub.linked(1, "c");
        std::thread::sleep(SOON * 2);
        assert_eq!(o.reads(), 0, "not at its prompt yet");
        o.hub.phase(1, Some(Idle), T + 5_000);
        until("its card", || o.says().as_deref() == Some("First."));
        // Linked last: once its first looks found nothing.
        let late = Own::new();
        let _w = late.watch();
        late.hub.phase(1, Some(Idle), T + 5_000);
        until("the looks' end", || late.hub.lock().turns.is_empty());
        late.add(&turn_lines("One", T, Some(("First.", T + 1_000))));
        late.hub.linked(1, "c");
        until("the late one's card", || late.says().as_deref() == Some("First."));
        o.hub.linked(1, "c");
        assert!(o.card().is_some());
        std::fs::remove_file(&o.file).unwrap();
        o.hub.linked(1, "d");
        assert_eq!(o.card(), None);
    }
}
