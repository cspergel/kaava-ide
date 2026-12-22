//! What the desktop says of its workspace, for phones (Kaava Remote; `kaava_ipc::remote`): its
//! projects and tab names, kept while the supervisor runs, so a phone finds its tabs with the
//! desktop closed too. Folders stay here: a phone names a project by its id. Also the limit on the
//! tabs phones start, the phones connected now, and the PIN ([`Pin`]).

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use kaava_ipc::{MAX_REMOTE_STARTS, PIN_AFTER, PIN_DIGITS, PIN_TRIES, RemoteRefusal, RemoteState, RemoteWorkspace, ServerMsg, SessionId};
use sha2::{Digest, Sha256};

use crate::{
    backlog::Backlog,
    phone_start::{add, live},
    timeline::capture::Phase,
};

const HOUR: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub struct Desk {
    said: Mutex<RemoteWorkspace>,
    desktops: Mutex<Vec<Weak<Backlog>>>,
    phones: Mutex<Vec<Weak<Backlog>>>,
    starts: Mutex<VecDeque<Instant>>,
    /// The phones connected now: their connection's key and name.
    here: Mutex<Vec<(usize, String)>>,
    pub pin: Mutex<Pin>,
    /// What phones did here (phone_log.rs).
    pub log: Mutex<crate::phone_log::Log>,
}

/// The PIN a phone away for [`PIN_AFTER`] must say. Kept as a salted, slow hash; the tries are
/// counted per phone, in memory.
#[derive(Default)]
pub struct Pin {
    /// `<salt>$<hash>`, both hex.
    kept: Option<String>,
    wrong: HashMap<String, u8>,
    /// When each phone let in was last heard from.
    seen: HashMap<String, Instant>,
}

const ROUNDS: u32 = 100_000;

fn hash(salt: &str, pin: &str) -> String {
    let mut h = Sha256::new().chain_update(salt).chain_update(pin).finalize();
    for _ in 0..ROUNDS {
        h = Sha256::new().chain_update(h).chain_update(salt).finalize();
    }
    h.iter().map(|b| format!("{b:02x}")).collect()
}

impl Pin {
    pub fn load(&mut self, kept: Option<String>) {
        self.kept = kept.filter(|k| k.contains('$'));
    }

    pub fn is_set(&self) -> bool {
        self.kept.is_some()
    }

    /// Sets the PIN, or removes it: what to keep. Every count starts over; phones let in stay in.
    pub fn set(&mut self, pin: Option<&str>) -> Result<Option<String>, RemoteRefusal> {
        if pin.is_some_and(|p| p.len() != PIN_DIGITS || !p.bytes().all(|b| b.is_ascii_digit())) {
            return Err(RemoteRefusal::Bad);
        }
        self.wrong.clear();
        self.kept = pin.map(|p| {
            let salt = uuid::Uuid::new_v4().simple().to_string();
            let h = hash(&salt, p);
            format!("{salt}${h}")
        });
        Ok(self.kept.clone())
    }

    /// Whether phone `device` may go on without the PIN at `now`.
    pub fn lets_in(&self, device: &str, now: Instant) -> bool {
        self.kept.is_none() || self.seen.get(device).is_some_and(|t| now.saturating_duration_since(*t) < PIN_AFTER)
    }

    /// Phone `device`, let in, is heard from.
    pub fn heard(&mut self, device: &str, now: Instant) {
        self.seen.insert(device.to_owned(), now);
    }

    pub fn tries(&self, device: &str) -> u8 {
        PIN_TRIES - self.wrong.get(device).copied().unwrap_or(0).min(PIN_TRIES)
    }

    /// Phone `device` says `pin`: whether it is let in. Locked out, not even the right one does.
    pub fn unlock(&mut self, device: &str, pin: &str, now: Instant) -> bool {
        let Some(kept) = &self.kept else { return true };
        if self.tries(device) == 0 {
            return false;
        }
        let (salt, want) = kept.split_once('$').expect("checked when loaded");
        if hash(salt, pin) != want {
            *self.wrong.entry(device.to_owned()).or_default() += 1;
            return false;
        }
        self.wrong.remove(device);
        self.heard(device, now);
        true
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
        let t = Tab { agent, state, since: now };
        let m = said(id, &t);
        tabs.insert(id, t);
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
    ServerMsg::TabState { session_id: id, agent: t.agent.map(str::to_owned), state: t.state, since: t.since }
}

/// As a phone is told it.
fn without_folders(mut w: RemoteWorkspace) -> ServerMsg {
    w.projects.iter_mut().for_each(|p| p.folder = None);
    ServerMsg::Workspace(w)
}

impl Desk {
    /// The desktop at `from` says `w`: kept, and passed on if it changed.
    pub fn tell(&self, w: RemoteWorkspace, from: &Arc<Backlog>) {
        let known = live(&self.desktops).iter().any(|d| Arc::ptr_eq(d, from));
        add(&self.desktops, from);
        if !known {
            from.send(self.phones_now());
        }
        let mut said = self.said.lock().unwrap();
        if *said == w {
            return;
        }
        *said = w.clone();
        let m = without_folders(w);
        for b in live(&self.phones) {
            b.send(m.clone());
        }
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
        phone.send(without_folders(said.clone()));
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
        let did = self.log.lock().unwrap().add(act, phone, &tab, id, now);
        self.tell_desktops(&ServerMsg::RemoteDid(did.clone()));
        did
    }

    /// The folder of project `id` (`None`: it has none), one start taken from the hour's.
    pub fn start_in(&self, id: &str, now: Instant) -> Result<Option<String>, RemoteRefusal> {
        let folder = self.said.lock().unwrap().projects.iter().find(|p| p.id == id).ok_or(RemoteRefusal::NoProject)?.folder.clone();
        let mut starts = self.starts.lock().unwrap();
        while starts.front().is_some_and(|t| now.saturating_duration_since(*t) >= HOUR) {
            starts.pop_front();
        }
        if starts.len() >= MAX_REMOTE_STARTS {
            return Err(RemoteRefusal::Limit);
        }
        starts.push_back(now);
        Ok(folder)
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

    /// The PIN: asked of a phone away for five minutes, not of one just heard from; five wrong ones
    /// lock that phone out, the right one then too, until it is set again; kept as no PIN.
    #[test]
    fn the_pin_lets_in_the_phone_that_says_it_and_locks_out_one_that_guesses() {
        let (mut p, t) = (Pin::default(), Instant::now());
        assert!(p.lets_in("a", t) && p.unlock("a", "anything", t), "none set");
        for bad in ["12345", "1234567", "12345x", ""] {
            assert_eq!(p.set(Some(bad)), Err(RemoteRefusal::Bad), "{bad:?}");
        }
        let kept = p.set(Some("481516")).unwrap().unwrap();
        assert!(!kept.contains("481516"));
        let mut p = Pin::default();
        p.load(Some(kept));
        assert!(!p.lets_in("a", t));
        assert!(!p.unlock("a", "000000", t) && p.tries("a") == 4);
        assert!(p.unlock("a", "481516", t) && p.tries("a") == 5);
        assert!(p.lets_in("a", t + PIN_AFTER - Duration::from_millis(1)) && !p.lets_in("a", t + PIN_AFTER) && !p.lets_in("b", t));
        for left in (0..5).rev() {
            assert!(!p.unlock("b", "000000", t));
            assert_eq!(p.tries("b"), left);
        }
        assert!(!p.unlock("b", "481516", t), "locked out");
        assert!(p.unlock("a", "481516", t), "another phone is not");
        assert_eq!(p.set(None), Ok(None));
        assert!(p.lets_in("b", t));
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
        assert!(!serde_json::to_string(&without_folders(d.said.lock().unwrap().clone())).unwrap().contains("C:"), "a folder told to a phone");
    }
}
