//! Result cards' hub (`kaava_ipc::cards`): when an agent has ended, its transcript is read once, on one
//! worker thread ([`crate::agents::claude::cards`]), and its card goes to every connection that sent
//! `watch_cards`. Until one does, nothing is read. Cards live in memory, by tab and agent: after a
//! restart they are made again from the transcripts, as the tab is followed again.
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
};

use kaava_ipc::{ChildState, ServerMsg, SessionId, SpyState, cards::ResultCard};

use crate::backlog::Backlog;

/// The most cards held (the oldest finished go first).
pub const CARDS_MAX: usize = 400;

/// Where agent `child` of tab `id` writes, and its conversation.
pub type Find = dyn Fn(SessionId, &str) -> Option<(PathBuf, String)> + Send + Sync;

type Key = (SessionId, String);

#[derive(Default)]
struct Book {
    cards: BTreeMap<Key, ResultCard>,
    /// Read, or waiting to be: by the time each finished (one that goes on and finishes again is read
    /// again).
    taken: BTreeMap<Key, u64>,
    jobs: VecDeque<ResultCard>,
    working: bool,
    watchers: Vec<Arc<Backlog>>,
}

pub struct CardHub {
    me: Weak<CardHub>,
    book: Mutex<Book>,
    find: Box<Find>,
}

impl CardHub {
    pub fn new(find: Box<Find>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self { me: me.clone(), book: Mutex::default(), find })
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
        if !b.jobs.is_empty() && !b.working {
            let me = self.me.clone();
            b.working = std::thread::Builder::new().name("result-cards".into()).spawn(move || work(&me)).is_ok();
        }
    }

    /// Tab `id` has gone: its cards go with it.
    pub fn gone(&self, id: SessionId) {
        let mut b = self.lock();
        b.cards.retain(|k, _| k.0 != id);
        b.taken.retain(|k, _| k.0 != id);
        b.jobs.retain(|c| c.session_id != id);
    }

    fn made(&self, card: ResultCard) {
        let mut b = self.lock();
        let key = (card.session_id, card.agent.clone());
        // Closed while it was read.
        if b.taken.get(&key) != Some(&card.finished_at) {
            return;
        }
        b.watchers.retain(|w| w.send(ServerMsg::Card(Box::new(card.clone()))));
        b.cards.insert(key, card);
        while b.cards.len() > CARDS_MAX {
            let Some(oldest) = b.cards.iter().min_by_key(|(_, c)| c.finished_at).map(|(k, _)| k.clone()) else { break };
            b.cards.remove(&oldest);
        }
    }
}

/// One transcript at a time, until none waits.
fn work(me: &Weak<CardHub>) {
    loop {
        let Some(hub) = me.upgrade() else { return };
        let job = {
            let mut b = hub.lock();
            match b.jobs.pop_front() {
                Some(j) => j,
                None => {
                    b.working = false;
                    return;
                }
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
        Child {
            id: id.into(),
            kind: ChildKind::Subagent,
            name: format!("agent {id}"),
            agent_type: None,
            model: None,
            effort: None,
            goal: None,
            state,
            started_at: 5,
            finished_at,
            tools: 1,
            last_tool: None,
            depth: 1,
            parent: None,
            branch: None,
            has_result: false,
            tokens: None,
            files_n: None,
        }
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
        let hub = CardHub::new(Box::new(move |_, _| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Some((path.clone(), "c".into()))
        }));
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
}
