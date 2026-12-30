//! What the desktop says of its workspace, for phones (Kaava Remote; `kaava_ipc::remote`): its
//! projects and tab names, kept while the supervisor runs, so a phone finds its tabs with the
//! desktop closed too. Folders stay here: a phone names a project by its id. Also the limit on the
//! tabs phones start, the phones connected now, and the PIN ([`Pin`]).

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use kaava_ipc::{MAX_REMOTE_STARTS, PIN_AFTER, PIN_DIGITS, PIN_TRIES, PhoneDevice, RemoteRefusal, RemoteState, RemoteWorkspace, ServerMsg, SessionId};
use sha2::{Digest, Sha256};

use crate::{
    backlog::Backlog,
    phone_start::{add, live},
    timeline::capture::Phase,
};

const HOUR: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct Desk {
    pub(crate) said: Mutex<RemoteWorkspace>,
    pub(crate) desktops: Mutex<Vec<Weak<Backlog>>>,
    phones: Mutex<Vec<Weak<Backlog>>>,
    starts: Mutex<VecDeque<Instant>>,
    /// The phones connected now: their connection's key and name.
    here: Mutex<Vec<(usize, String)>>,
    pub pin: Mutex<Pin>,
    /// Held while the PIN is set or removed, from the old one's check to the new one saved: one at a time.
    pub pin_change: Mutex<()>,
    /// The tasks phones gave, asked of the desktop.
    asks: Mutex<Asks>,
    /// The critiques and discussions phones asked for (duo.rs).
    pub(crate) duos: crate::duo::Kept,
    salt: Salt,
    /// What phones did here (phone_log.rs).
    pub log: Mutex<crate::phone_log::Log>,
}

/// The PIN a phone away for [`PIN_AFTER`] must say. Kept as a salted, slow hash; the tries are
/// counted per phone, and saved: a restart gives none back.
#[derive(Default)]
pub struct Pin {
    /// `<salt>$<hash>`, both hex.
    kept: Option<String>,
    wrong: BTreeMap<String, u8>,
    /// Tries being looked at now.
    trying: HashMap<String, u8>,
    /// `wrong` changed since it was saved.
    unsaved: bool,
    /// When each phone let in was last heard from.
    seen: HashMap<String, Instant>,
}

/// How long a phone's task is remembered: asked again meanwhile, it is answered and not given again.
const ASK_KEPT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Asks {
    last: u64,
    list: Vec<Ask>,
}

/// A task a phone gave ([`Desk::give`]).
struct Ask {
    /// The desktop's word for it.
    n: u64,
    /// The phone's.
    id: String,
    phone: Weak<Backlog>,
    /// Who asked, and from which tab.
    device: Option<PhoneDevice>,
    lead: SessionId,
    at: Instant,
    answer: Option<ServerMsg>,
}

/// A task given from a phone, answered: who gave it, and from which tab.
#[derive(Debug, PartialEq, Eq)]
pub struct Given {
    pub device: Option<PhoneDevice>,
    pub lead: SessionId,
}

/// The task itself: from which tab, to whom, in what words.
#[derive(Clone, Copy)]
pub struct Gift<'a> {
    pub lead: SessionId,
    pub agent: &'a str,
    pub text: &'a str,
}

const ROUNDS: u32 = 100_000;

pub(crate) fn hash(salt: &str, pin: &str) -> String {
    let mut h = Sha256::new().chain_update(salt).chain_update(pin).finalize();
    for _ in 0..ROUNDS {
        h = Sha256::new().chain_update(h).chain_update(salt).finalize();
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

/// What to keep of PIN `pin` (`None`: none, it is removed). Slow on purpose: never under a lock.
pub fn hashed(pin: Option<&str>) -> Result<Option<String>, RemoteRefusal> {
    if pin.is_some_and(|p| p.len() != PIN_DIGITS || !p.bytes().all(|b| b.is_ascii_digit())) {
        return Err(RemoteRefusal::Bad);
    }
    Ok(pin.map(|p| {
        let salt = uuid::Uuid::new_v4().simple().to_string();
        let h = hash(&salt, p);
        format!("{salt}${h}")
    }))
}

impl Pin {
    pub fn load(&mut self, kept: Option<String>, wrong: BTreeMap<String, u8>) {
        self.kept = kept.filter(|k| k.contains('$'));
        self.wrong = wrong;
    }

    pub fn is_set(&self) -> bool {
        self.kept.is_some()
    }

    /// The PIN is `kept` now ([`hashed`]). Every count starts over; phones let in stay in.
    pub fn put(&mut self, kept: Option<String>) {
        self.wrong.clear();
        self.unsaved = false;
        self.kept = kept;
    }

    /// Whether phone `device` may go on without the PIN at `now`.
    pub fn lets_in(&self, device: &str, now: Instant) -> bool {
        self.kept.is_none() || (self.tries(device) > 0 && self.seen.get(device).is_some_and(|t| now.saturating_duration_since(*t) < PIN_AFTER))
    }

    /// Phone `device`, let in, is heard from.
    pub fn heard(&mut self, device: &str, now: Instant) {
        self.seen.insert(device.to_owned(), now);
    }

    pub fn tries(&self, device: &str) -> u8 {
        PIN_TRIES - self.wrong.get(device).copied().unwrap_or(0).min(PIN_TRIES)
    }

    /// The wrong tries, by phone, to keep.
    pub fn wrong(&self) -> BTreeMap<String, u8> {
        self.wrong.clone()
    }
}

impl Desk {
    /// Phone `device` says `pin`: whether it is let in. Locked out, not even the right one does.
    pub fn unlock(&self, device: &str, pin: &str, now: Instant) -> bool {
        let right = self.right(device, pin, &hash);
        if right {
            self.pin.lock().unwrap().heard(device, now);
        }
        right
    }

    /// Whether `pin`, said by phone `device`, is the PIN (or there is none): a wrong one is a try less.
    /// `hash`, slow, runs with the lock free, so no other phone or window waits for it (found
    /// 2026-12-29); the try is taken before it, so tries at once are no more than tries in turn.
    pub fn right(&self, device: &str, pin: &str, hash: &dyn Fn(&str, &str) -> String) -> bool {
        let kept = {
            let mut p = self.pin.lock().unwrap();
            let Some(kept) = p.kept.clone() else { return true };
            if p.tries(device) <= p.trying.get(device).copied().unwrap_or(0) {
                return false;
            }
            *p.trying.entry(device.to_owned()).or_default() += 1;
            kept
        };
        let (salt, want) = kept.split_once('$').expect("checked when loaded");
        let right = hash(salt, pin) == want;
        let mut p = self.pin.lock().unwrap();
        if let Some(n) = p.trying.get_mut(device) {
            *n -= 1;
            if *n == 0 {
                p.trying.remove(device);
            }
        }
        if p.kept.as_ref() != Some(&kept) {
            // Set again or removed meanwhile: this said the old one.
            return p.kept.is_none();
        }
        if right {
            p.unsaved |= p.wrong.remove(device).is_some();
        } else {
            *p.wrong.entry(device.to_owned()).or_default() += 1;
            p.unsaved = true;
        }
        right
    }

    /// Whether the wrong tries changed since this was last asked: to be saved.
    pub fn tries_unsaved(&self) -> bool {
        std::mem::take(&mut self.pin.lock().unwrap().unsaved)
    }
}

/// What each tab runs and is doing, for phones: told by `session.rs` whenever a tab's settled
/// signals or its link change.
#[derive(Default)]
pub struct TabStates {
    tabs: Mutex<BTreeMap<SessionId, Tab>>,
    phones: Mutex<Vec<Weak<Backlog>>>,
}

#[derive(Clone, PartialEq, Eq)]
struct Tab {
    agent: Option<&'static str>,
    state: Option<RemoteState>,
    since: u64,
    /// The agents it sent out that still work.
    helpers: u32,
}

impl TabStates {
    /// Tab `id` runs `agent` now, in `phase`, at `now` (Unix ms).
    pub fn tell(&self, id: SessionId, agent: Option<&'static str>, phase: Option<Phase>, now: u64) {
        let mut tabs = self.tabs.lock().unwrap();
        let was = tabs.get(&id).filter(|t| t.agent == agent);
        let state = phase.map(|p| match p {
            Phase::Working => RemoteState::Working,
            Phase::NeedsYou => RemoteState::NeedsYou,
            // At its prompt after a turn: done, and it stays so until the next one.
            Phase::Idle if was.is_some_and(|t| matches!(t.state, Some(RemoteState::Working | RemoteState::NeedsYou | RemoteState::Done))) => RemoteState::Done,
            Phase::Idle => RemoteState::Idle,
        });
        if was.is_some_and(|t| t.state == state) {
            return;
        }
        let t = Tab { agent, state, since: now, helpers: was.map_or(0, |t| t.helpers) };
        let m = said(id, &t);
        tabs.insert(id, t);
        for b in live(&self.phones) {
            b.send(m.clone());
        }
    }

    /// `n` agents that tab `id` sent out work now. With the last one over, a tab whose turn had ended
    /// is done as of `now`.
    pub fn helpers(&self, id: SessionId, n: u32, now: u64) {
        let mut tabs = self.tabs.lock().unwrap();
        let Some(t) = tabs.get_mut(&id).filter(|t| t.helpers != n) else { return };
        t.helpers = n;
        if n == 0 && t.state == Some(RemoteState::Done) {
            t.since = now;
        }
        let m = said(id, t);
        for b in live(&self.phones) {
            b.send(m.clone());
        }
    }

    /// Tab `id` has ended or gone.
    pub fn gone(&self, id: SessionId) {
        self.tabs.lock().unwrap().remove(&id);
    }

    /// `phone` is told each tab now, and each change.
    pub fn watch(&self, phone: &Arc<Backlog>) {
        let tabs = self.tabs.lock().unwrap();
        add(&self.phones, phone);
        for (id, t) in tabs.iter() {
            phone.send(said(*id, t));
        }
    }
}

fn said(id: SessionId, t: &Tab) -> ServerMsg {
    ServerMsg::TabState { session_id: id, agent: t.agent.map(str::to_owned), state: t.state, since: t.since, helpers: t.helpers }
}

/// What the marks of this run are made with ([`kaava_ipc::RemoteTask::mark`]).
struct Salt(String);

impl Default for Salt {
    fn default() -> Self {
        Self(uuid::Uuid::new_v4().simple().to_string())
    }
}

impl Desk {
    /// `w` as a phone is told it: no folder, plain words for what failed, a mark for each task's tree, and whether the desktop is there.
    fn for_phones(&self, mut w: RemoteWorkspace, open: bool) -> ServerMsg {
        w.projects.iter_mut().for_each(|p| p.folder = None);
        for t in &mut w.tasks {
            t.copy = None;
            t.why = t.why.take().map(|w| crate::task_copy::why_for_phone(&w));
            t.mark = t.tree.take().map(|tree| {
                let h = Sha256::new().chain_update(&self.salt.0).chain_update(t.id.to_le_bytes()).chain_update(tree).finalize();
                h.iter().take(8).map(|b| format!("{b:02x}")).collect()
            });
        }
        for d in &mut w.duos {
            d.words = crate::duo::plain(&d.words).unwrap_or_default();
            d.more = d.more.take().and_then(|m| crate::duo::plain(&m));
        }
        w.open = open;
        ServerMsg::Workspace(w)
    }

    /// The desktop at `from` says `w`: kept, and passed on if it changed.
    pub fn tell(&self, w: RemoteWorkspace, from: &Arc<Backlog>) {
        let known = live(&self.desktops).iter().any(|d| Arc::ptr_eq(d, from));
        add(&self.desktops, from);
        if !known {
            from.send(self.phones_now());
        }
        let mut said = self.said.lock().unwrap();
        if *said == w && known {
            return;
        }
        *said = w.clone();
        let m = self.for_phones(w, true);
        for b in live(&self.phones) {
            b.send(m.clone());
        }
    }

    /// Connection `gone` has ended: with the last desktop, phones are told its window is closed.
    pub fn forget(&self, gone: &Arc<Backlog>) {
        let said = self.said.lock().unwrap();
        {
            let mut d = self.desktops.lock().unwrap();
            let was = d.len();
            d.retain(|w| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), Arc::as_ptr(gone)));
            if d.len() == was || !d.is_empty() {
                return;
            }
        }
        let m = self.for_phones(said.clone(), false);
        for b in live(&self.phones) {
            b.send(m.clone());
        }
    }

    /// The folder of task `id`'s copy.
    pub fn copy_of(&self, id: u64) -> Option<String> {
        self.said.lock().unwrap().tasks.iter().find(|t| t.id == id)?.copy.clone()
    }

    /// Phone `phone` (the paired `device`) gives a task: asked of the desktop, which answers
    /// [`Self::taken`]. What to say at once; `None`: it is asked, now or already, and the answer comes.
    pub fn give(&self, phone: &Arc<Backlog>, device: Option<PhoneDevice>, id: &str, task: Gift<'_>, now: Instant) -> Option<ServerMsg> {
        let Gift { lead, agent, text } = task;
        let mut asks = self.asks.lock().unwrap();
        asks.list.retain(|a| now.saturating_duration_since(a.at) < ASK_KEPT);
        if let Some(a) = asks.list.iter_mut().find(|a| a.id == id && a.device == device) {
            // The same phone again, maybe on a new connection: the answer goes there.
            a.phone = Arc::downgrade(phone);
            return a.answer.clone();
        }
        let no = |why: RemoteRefusal| Some(ServerMsg::TaskGiven { id: id.to_owned(), task: None, refused: Some(why) });
        let Some(desktop) = live(&self.desktops).pop() else { return no(RemoteRefusal::NoWindow) };
        // Only from a tab the desktop has, to an agent it says can take one from there.
        let gives = self.said.lock().unwrap().projects.iter().flat_map(|p| &p.tabs).find(|t| t.session_id == lead).map(|t| t.gives.iter().any(|a| a == agent));
        match gives {
            None => return no(RemoteRefusal::NoSession),
            Some(false) => return no(RemoteRefusal::NoTask),
            Some(true) => {}
        }
        if !self.one_more(now) {
            return no(RemoteRefusal::Limit);
        }
        asks.last += 1;
        let n = asks.last;
        asks.list.push(Ask { n, id: id.to_owned(), phone: Arc::downgrade(phone), device, lead, at: now, answer: None });
        desktop.send(ServerMsg::TaskAsked { ask: n, session_id: lead, agent: agent.to_owned(), text: text.to_owned() });
        None
    }

    /// The desktop opened `task` for ask `n`, or could not: its phone is told, once. What was given.
    pub fn taken(&self, n: u64, task: Option<u64>) -> Option<Given> {
        let mut asks = self.asks.lock().unwrap();
        let a = asks.list.iter_mut().find(|a| a.n == n && a.answer.is_none())?;
        let m = ServerMsg::TaskGiven { id: a.id.clone(), task, refused: task.is_none().then_some(RemoteRefusal::NoTask) };
        a.answer = Some(m.clone());
        if let Some(b) = a.phone.upgrade() {
            b.send(m);
        }
        task.map(|_| Given { device: a.device.clone(), lead: a.lead })
    }

    fn phones_now(&self) -> ServerMsg {
        let pin = self.pin.lock().unwrap().is_set();
        ServerMsg::RemotePhones { names: self.here.lock().unwrap().iter().map(|(_, n)| n.clone()).collect(), pin }
    }

    /// A PIN was set or removed: the desktops are told.
    pub fn pin_changed(&self) {
        self.tell_desktops(&self.phones_now());
    }

    /// Connection `conn` is phone `name`, or has gone (`None`): the desktop is told.
    pub fn phone(&self, conn: usize, name: Option<&str>) {
        let was = {
            let mut here = self.here.lock().unwrap();
            let was = here.clone();
            here.retain(|(c, _)| *c != conn);
            here.extend(name.map(|n| (conn, n.to_owned())));
            if *here == was {
                return;
            }
            was
        };
        drop(was);
        self.tell_desktops(&self.phones_now());
    }

    /// `phone` is told now, and on each change.
    pub fn watch(&self, phone: &Arc<Backlog>) {
        let said = self.said.lock().unwrap();
        add(&self.phones, phone);
        phone.send(self.for_phones(said.clone(), !live(&self.desktops).is_empty()));
    }

    /// Remote has been switched off: every phone is told, and none is told anything more.
    pub fn off(&self) {
        for b in live(&Mutex::new(std::mem::take(&mut *self.phones.lock().unwrap()))) {
            b.send(ServerMsg::RemoteOff);
        }
    }

    pub fn tell_desktops(&self, m: &ServerMsg) {
        for b in live(&self.desktops) {
            b.send(m.clone());
        }
    }

    /// Tab `id`'s name as the desktop says it.
    pub fn tab_name(&self, id: SessionId) -> Option<String> {
        self.said.lock().unwrap().projects.iter().flat_map(|p| &p.tabs).find(|t| t.session_id == id).map(|t| t.name.clone())
    }

    /// Phone `phone` did `act` in tab `id` (`title`: what to call it if the desktop has not named it):
    /// recorded, the desktops told. Returns the entry, to keep.
    pub fn did(&self, act: kaava_ipc::RemoteAct, phone: &str, id: SessionId, title: Option<String>, now: u64) -> kaava_ipc::RemoteDid {
        let tab = self.tab_name(id).or(title).unwrap_or_default();
        self.did_as(act, phone, id, tab, now)
    }

    /// As [`Self::did`], the tab called `tab`.
    pub fn did_as(&self, act: kaava_ipc::RemoteAct, phone: &str, id: SessionId, tab: String, now: u64) -> kaava_ipc::RemoteDid {
        let did = self.log.lock().unwrap().add(act, phone, &tab, id, now);
        self.tell_desktops(&ServerMsg::RemoteDid(did.clone()));
        did
    }

    /// The folder of project `id` (`None`: it has none), one start taken from the hour's.
    pub fn start_in(&self, id: &str, now: Instant) -> Result<Option<String>, RemoteRefusal> {
        let folder = self.said.lock().unwrap().projects.iter().find(|p| p.id == id).ok_or(RemoteRefusal::NoProject)?.folder.clone();
        if self.one_more(now) { Ok(folder) } else { Err(RemoteRefusal::Limit) }
    }

    /// One start more in this hour, tabs and tasks together; `false`: there were enough.
    pub(crate) fn one_more(&self, now: Instant) -> bool {
        let mut starts = self.starts.lock().unwrap();
        while starts.front().is_some_and(|t| now.saturating_duration_since(*t) >= HOUR) {
            starts.pop_front();
        }
        if starts.len() >= MAX_REMOTE_STARTS {
            return false;
        }
        starts.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use kaava_ipc::RemoteProject;

    use super::*;

    /// Done is a turn finished, and lasts until the next; an agent that has just come is idle; one
    /// that leaves is a shell again. Told once per change, with when it began.
    #[test]
    fn a_tabs_state_follows_its_agents_turns() {
        use RemoteState as S;
        let t = TabStates::default();
        let mut seen = Vec::new();
        for (agent, phase, now) in [
            (None, None, 1),
            (Some("claude"), Some(Phase::Idle), 2),
            (Some("claude"), Some(Phase::Idle), 3),
            (Some("claude"), Some(Phase::Working), 4),
            (Some("claude"), Some(Phase::NeedsYou), 5),
            (Some("claude"), Some(Phase::Idle), 6),
            (Some("claude"), Some(Phase::Idle), 7),
            (None, None, 8),
            (Some("codex"), Some(Phase::Idle), 9),
        ] {
            t.tell(1, agent, phase, now);
            let now = t.tabs.lock().unwrap()[&1].clone();
            if seen.last() != Some(&now) {
                seen.push(now);
            }
        }
        let seen: Vec<_> = seen.into_iter().map(|t| (t.agent, t.state, t.since)).collect();
        assert_eq!(seen, [(None, None, 1), (Some("claude"), Some(S::Idle), 2), (Some("claude"), Some(S::Working), 4), (Some("claude"), Some(S::NeedsYou), 5), (Some("claude"), Some(S::Done), 6), (None, None, 8), (Some("codex"), Some(S::Idle), 9)]);
    }

    /// A turn that ended while agents it sent out still work says so; done is dated by the last of them.
    #[test]
    fn a_tab_is_done_when_the_agents_it_sent_out_are() {
        use RemoteState as S;
        let t = TabStates::default();
        let now = || t.tabs.lock().unwrap().get(&1).map(|t| (t.state, t.since, t.helpers));
        t.helpers(1, 2, 1);
        assert_eq!(now(), None, "a tab not known is not made");
        t.tell(1, Some("claude"), Some(Phase::Working), 2);
        t.helpers(1, 2, 3);
        assert_eq!(now(), Some((Some(S::Working), 2, 2)));
        t.tell(1, Some("claude"), Some(Phase::Idle), 4);
        assert_eq!(now(), Some((Some(S::Done), 4, 2)), "its turn is over, two still work");
        t.helpers(1, 1, 5);
        assert_eq!(now(), Some((Some(S::Done), 4, 1)));
        t.helpers(1, 0, 6);
        assert_eq!(now(), Some((Some(S::Done), 6, 0)));
        t.helpers(1, 0, 7);
        assert_eq!(now(), Some((Some(S::Done), 6, 0)), "once");
    }

    /// The PIN: asked of a phone away for five minutes, not of one just heard from; five wrong ones
    /// lock that phone out, the right one then too, until it is set again; kept as no PIN.
    #[test]
    fn the_pin_lets_in_the_phone_that_says_it_and_locks_out_one_that_guesses() {
        let (d, t) = (Desk::default(), Instant::now());
        let lets_in = |id: &str, t| d.pin.lock().unwrap().lets_in(id, t);
        let tries = |id: &str| d.pin.lock().unwrap().tries(id);
        assert!(lets_in("a", t) && d.unlock("z", "anything", t), "none set");
        for bad in ["12345", "1234567", "12345x", ""] {
            assert_eq!(hashed(Some(bad)), Err(RemoteRefusal::Bad), "{bad:?}");
        }
        let kept = hashed(Some("481516")).unwrap().unwrap();
        assert!(!kept.contains("481516"));
        d.pin.lock().unwrap().load(Some(kept.clone()), BTreeMap::new());
        assert!(!lets_in("a", t));
        assert!(!d.unlock("a", "000000", t) && tries("a") == 4 && d.tries_unsaved());
        assert!(d.unlock("a", "481516", t) && tries("a") == 5 && d.tries_unsaved());
        assert!(d.unlock("a", "481516", t) && !d.tries_unsaved());
        assert!(lets_in("a", t + PIN_AFTER - Duration::from_millis(1)) && !lets_in("a", t + PIN_AFTER) && !lets_in("b", t));
        for left in (0..5).rev() {
            assert!(!d.unlock("b", "000000", t));
            assert_eq!(tries("b"), left);
        }
        assert!(!d.unlock("b", "481516", t), "locked out");
        assert!(d.unlock("a", "481516", t), "another phone is not");
        // As kept over a restart: still locked out.
        let wrong = d.pin.lock().unwrap().wrong();
        let again = Desk::default();
        again.pin.lock().unwrap().load(Some(kept), wrong);
        assert!(!again.unlock("b", "481516", t) && again.unlock("a", "481516", t));
        // One let in that then guesses at the PIN to change it is out too.
        for _ in 0..5 {
            assert!(!d.right("a", "000000", &hash));
        }
        assert!(!lets_in("a", t));
        d.pin.lock().unwrap().put(hashed(None).unwrap());
        assert!(lets_in("b", t));
    }

    /// 2026-12-29, must fail: the slow hash held the lock every phone's every message takes. Tries at once
    /// are still counted: no more than five are looked at.
    #[test]
    fn the_pins_hash_holds_nobody_up_and_tries_at_once_are_counted() {
        let d = Desk::default();
        d.pin.lock().unwrap().load(Some("salt$right".into()), BTreeMap::new());
        let looked = std::cell::Cell::new(0);
        // Each try starts the next before it is done: all of them at once.
        fn guess(d: &Desk, looked: &std::cell::Cell<u32>, more: u32) -> bool {
            d.right("a", "000000", &|_, _| {
                assert!(d.pin.try_lock().is_ok(), "the lock is held through the hash");
                looked.set(looked.get() + 1);
                if more > 0 {
                    assert!(!guess(d, looked, more - 1));
                }
                "wrong".into()
            })
        }
        assert!(!guess(&d, &looked, 9));
        assert_eq!((looked.get(), d.pin.lock().unwrap().tries("a")), (5, 0));
    }

    const DESK: usize = 1 << 20;

    fn client() -> Arc<Backlog> {
        Arc::new(Backlog::new(DESK, DESK / 2))
    }

    /// What was queued for `b`, as JSON.
    async fn heard(b: &Arc<Backlog>) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        while let Ok(Some(batch)) = tokio::time::timeout(Duration::from_millis(20), b.next()).await {
            out.extend(batch.messages.iter().filter_map(|m| m.to_text().ok()).map(|t| serde_json::from_str(t).unwrap()));
        }
        out
    }

    fn phone(id: &str) -> Option<PhoneDevice> {
        Some(PhoneDevice { id: id.into(), name: "iPhone".into() })
    }

    /// The desktop's tab 3 can give Codex a task; tab 4 none.
    fn with_task() -> RemoteWorkspace {
        serde_json::from_value(serde_json::json!({
            "projects": [{ "id": "p1", "name": "shop", "folder": r"C:\work", "tabs": [{ "session_id": 3, "name": "a", "gives": ["codex"] }, { "session_id": 4, "name": "b" }] }],
            "tasks": [{ "id": 12, "lead": 3, "title": "t", "stage": "ready", "copy": r"C:\copies\t" }],
        }))
        .unwrap()
    }

    /// Phones are told the tasks without their copies' folders, and whether the desktop is there.
    #[tokio::test]
    async fn a_phone_is_told_the_tasks_without_folders_and_when_the_window_closes() {
        let (d, pc, ph) = (Desk::default(), client(), client());
        d.tell(with_task(), &pc);
        d.watch(&ph);
        let told = heard(&ph).await;
        assert!(!serde_json::to_string(&told).unwrap().contains("C:"), "{told:?}");
        assert_eq!((told[0]["tasks"][0]["id"].as_u64(), told[0]["open"].as_bool()), (Some(12), Some(true)));
        assert_eq!((d.copy_of(12).as_deref(), d.copy_of(13)), (Some(r"C:\copies\t"), None));
        d.forget(&ph);
        assert!(heard(&ph).await.is_empty(), "not a desktop");
        d.forget(&pc);
        let told = heard(&ph).await;
        assert_eq!((told.len(), told[0]["tasks"][0]["id"].as_u64(), told[0].get("open")), (1, Some(12), None), "its tasks stay, the window is closed");
        // Back, with the very same to say: told open again.
        let again = client();
        d.tell(with_task(), &again);
        assert_eq!(heard(&ph).await[0]["open"].as_bool(), Some(true));
    }

    /// What went wrong can be git's or Windows' own words, a folder and the user's name among them. A
    /// phone is told a plain sentence; the desktop's own text stays as it was.
    #[tokio::test]
    async fn a_phone_is_told_why_a_task_failed_without_a_path() {
        let (d, pc, ph) = (Desk::default(), client(), client());
        d.watch(&ph);
        heard(&ph).await;
        let mut said = Vec::new();
        for why in [
            r"C:\Users\somebody\shop isn't in a Git repository, so there is nothing to make a copy of",
            r"Unable to create 'C:/Users/somebody/shop/.git/index.lock': File exists.",
            r"detected dubious ownership in repository at '//server/share/somebody/shop'",
            r"unable to open object pack directory: /c/Users/somebody/shop/.git/objects/pack",
            r"could not lock config file somebody~1\config",
            r"the copy couldn't be made: C:\Users\somebody\x: Access is denied. (os error 5)",
        ] {
            let mut w = with_task();
            (w.tasks[0].stage, w.tasks[0].why) = (kaava_ipc::RemoteStage::Failed, Some(why.into()));
            d.tell(w, &pc);
            // Different texts may be one sentence, but each is told.
            let told = heard(&ph).await;
            let to_phone = told[0]["tasks"][0]["why"].as_str().unwrap().to_owned();
            assert!(!to_phone.contains(['\\', '/']) && !to_phone.contains("somebody") && to_phone.len() > 10, "{to_phone}");
            assert_eq!(d.said.lock().unwrap().tasks[0].why.as_deref(), Some(why), "the PC keeps it whole");
            said.push(to_phone);
        }
        assert!(said[0].contains("Git repository") && said[1].contains("Another Git command") && said[2].contains("another Windows user"), "{said:?}");
        assert_eq!((&said[3], &said[4]), (&said[5], &said[5]), "words Kaava doesn't know");
    }

    /// A phone is told a mark that changes with what a task changed, and only with that; never the tree
    /// it stands for, nor a mark the desktop made up.
    #[tokio::test]
    async fn a_phone_is_told_a_mark_that_changes_with_a_tasks_changes() {
        let (d, pc, ph) = (Desk::default(), client(), client());
        let (one, two) = ("a".repeat(40), "b".repeat(40));
        let with = |tree: Option<&str>, title: &str| {
            let mut w = with_task();
            (w.tasks[0].tree, w.tasks[0].mark, w.tasks[0].title) = (tree.map(str::to_owned), Some("made-up".into()), title.into());
            w
        };
        d.tell(with(Some(&one), "t"), &pc);
        d.watch(&ph);
        let mut marks = Vec::new();
        for (tree, title) in [(Some(&two), "t"), (Some(&two), "renamed"), (Some(&one), "t"), (None, "t")] {
            marks.extend(heard(&ph).await);
            d.tell(with(tree.map(String::as_str), title), &pc);
        }
        marks.extend(heard(&ph).await);
        let all = serde_json::to_string(&marks).unwrap();
        assert!(!all.contains(&one[..8]) && !all.contains(&two[..8]) && !all.contains("tree") && !all.contains("made-up"), "{all}");
        let m: Vec<Option<&str>> = marks.iter().map(|m| m["tasks"][0]["mark"].as_str()).collect();
        assert_eq!(m.len(), 5);
        assert!(m[0].is_some_and(|a| a.len() == 16) && m[1].is_some() && m[0] != m[1], "{m:?}");
        assert_eq!((m[2], m[3], m[4]), (m[1], m[0], None), "the same changes, the same mark");
        // Another supervisor's marks are others: a mark can't be matched with content known elsewhere.
        let (other, ph) = (Desk::default(), client());
        other.tell(with(Some(&one), "t"), &pc);
        other.watch(&ph);
        assert_ne!(heard(&ph).await[0]["tasks"][0]["mark"].as_str(), m[0]);
    }

    /// A task goes to the desktop only from a tab it has, to an agent it offers there, while its window
    /// is open and the hour's starts last; the phone hears once, and the same ask is not given twice.
    #[tokio::test]
    async fn a_phones_task_is_asked_of_the_desktop_once_or_refused() {
        let (d, pc, ph, t) = (Desk::default(), client(), client(), Instant::now());
        let why = |r: Option<ServerMsg>| match r {
            Some(ServerMsg::TaskGiven { refused, task: None, .. }) => refused,
            other => panic!("{other:?}"),
        };
        let give = |id: &str, lead, agent: &str, at| d.give(&ph, phone("a"), id, Gift { lead, agent, text: "Add tests" }, at);
        assert_eq!(why(give("t1", 3, "codex", t)), Some(RemoteRefusal::NoWindow));
        d.tell(with_task(), &pc);
        heard(&pc).await;
        assert_eq!(why(give("t1", 9, "codex", t)), Some(RemoteRefusal::NoSession), "a session the desktop has not");
        assert_eq!(why(give("t1", 4, "codex", t)), Some(RemoteRefusal::NoTask), "a tab that gives none");
        assert_eq!(why(give("t1", 3, "claude", t)), Some(RemoteRefusal::NoTask), "an agent not offered there");
        assert!(heard(&pc).await.is_empty(), "nothing refused reached the desktop");
        assert_eq!(give("t1", 3, "codex", t), None);
        let asked = heard(&pc).await;
        assert_eq!((asked.len(), &asked[0]["type"], &asked[0]["session_id"], &asked[0]["text"]), (1, &"task_asked".into(), &3.into(), &"Add tests".into()));
        assert_eq!(give("t1", 3, "codex", t), None, "on its way");
        assert!(heard(&pc).await.is_empty(), "asked once");
        let n = asked[0]["ask"].as_u64().unwrap();
        assert_eq!(d.taken(n + 1, Some(12)), None, "nobody asked that");
        assert_eq!(d.taken(n, Some(12)), Some(Given { device: phone("a"), lead: 3 }));
        assert_eq!(d.taken(n, Some(13)), None, "answered once");
        let said = heard(&ph).await;
        assert_eq!((said.len(), &said[0]["id"], &said[0]["task"]), (1, &"t1".into(), &12.into()));
        // The answer was lost and it asks again: the same answer, nothing more given.
        assert!(matches!(give("t1", 3, "codex", t + ASK_KEPT / 2), Some(ServerMsg::TaskGiven { task: Some(12), .. })));
        assert!(heard(&pc).await.is_empty());
        // Another phone's id is its own.
        assert_eq!(d.give(&ph, phone("b"), "t1", Gift { lead: 3, agent: "codex", text: "Other" }, t), None);
        let n = heard(&pc).await[0]["ask"].as_u64().unwrap();
        assert_eq!(d.taken(n, None), None, "the desktop could not: nothing to record");
        assert_eq!(heard(&ph).await[0]["refused"], "no_task");
        for k in 2..MAX_REMOTE_STARTS {
            assert_eq!(give(&format!("m{k}"), 3, "codex", t), None);
        }
        assert_eq!(why(give("last", 3, "codex", t)), Some(RemoteRefusal::Limit), "with the hour's other starts");
    }

    #[test]
    fn a_start_needs_a_project_of_the_desktops_and_counts_toward_the_hour() {
        let (d, t) = (Desk::default(), Instant::now());
        assert_eq!(d.start_in("p1", t), Err(RemoteRefusal::NoProject));
        d.said.lock().unwrap().projects = vec![RemoteProject { id: "p1".into(), name: "shop".into(), folder: Some(r"C:\work".into()), color: None, tabs: vec![] }];
        for _ in 0..MAX_REMOTE_STARTS {
            assert_eq!(d.start_in("p1", t), Ok(Some(r"C:\work".into())));
        }
        assert_eq!(d.start_in("p1", t + HOUR - Duration::from_millis(1)), Err(RemoteRefusal::Limit));
        assert!(d.start_in("p1", t + HOUR).is_ok());
        assert!(!serde_json::to_string(&d.for_phones(d.said.lock().unwrap().clone(), true)).unwrap().contains("C:"), "a folder told to a phone");
    }
}
