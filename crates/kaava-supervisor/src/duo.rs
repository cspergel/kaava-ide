//! A critique or a discussion asked for from a phone (`kaava_ipc::duo`): passed on to the desktop's
//! window, which decides and runs it, and its answer passed back. Each ask reaches the desktop once.
use std::{
    sync::{Arc, Mutex, Weak},
    time::Instant,
};

use kaava_ipc::{DUO_KEPT, DuoKind, MAX_DUO_WHY, MAX_REMOTE_ID, MAX_REVIEW_ASK, PhoneDevice, RemoteRefusal, ServerMsg, SessionId};

use crate::{backlog::Backlog, desk::Desk, phone_start::live};

/// What a phone asked for.
#[derive(Clone, Copy)]
pub struct Wish<'a> {
    pub tab: SessionId,
    pub with: Option<SessionId>,
    pub kind: DuoKind,
    pub text: &'a str,
}

/// One that began: who asked, and what the record says of it.
#[derive(Debug, PartialEq, Eq)]
pub struct Begun {
    pub device: Option<PhoneDevice>,
    pub tab: SessionId,
    pub what: String,
}

#[derive(Default)]
pub struct Asks {
    last: u64,
    list: Vec<Ask>,
}

struct Ask {
    /// The desktop's word for it.
    n: u64,
    /// The phone's.
    id: String,
    phone: Weak<Backlog>,
    device: Option<PhoneDevice>,
    tab: SessionId,
    kind: DuoKind,
    at: Instant,
    answer: Option<ServerMsg>,
}

fn no(id: &str, refused: RemoteRefusal, why: Option<String>) -> ServerMsg {
    ServerMsg::DuoStarted { id: id.to_owned(), refused: Some(refused), why }
}

/// The desktop's words as a phone is told them: one short sentence, never a folder.
pub(crate) fn plain(why: &str) -> Option<String> {
    let w: String = why.chars().filter(|c| !c.is_control()).take(MAX_DUO_WHY).collect();
    (!w.trim().is_empty() && !w.contains('\\')).then_some(w)
}

/// Why this can't be asked of the desktop at all, as for any text a phone sends.
fn bad(id: &str, text: &str) -> Option<ServerMsg> {
    let id_ok = !id.is_empty() && id.len() <= MAX_REMOTE_ID && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
    if !id_ok {
        // Not said back: it is no id.
        return Some(no("", RemoteRefusal::Bad, None));
    }
    let control = text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'));
    (control || text.trim().is_empty() || text.encode_utf16().count() > MAX_REVIEW_ASK).then(|| no(id, RemoteRefusal::Bad, None))
}

impl Desk {
    /// Phone `phone` (the paired `device`) asks for `wish`. What to say at once; `None`: the desktop
    /// is asked, now or already, and its answer comes ([`Self::duo_taken`]).
    pub fn duo_start(&self, phone: &Arc<Backlog>, device: Option<PhoneDevice>, id: &str, wish: Wish<'_>, now: Instant) -> Option<ServerMsg> {
        if let Some(m) = bad(id, wish.text) {
            return Some(m);
        }
        let mut asks = self.duos.lock().unwrap();
        asks.list.retain(|a| now.saturating_duration_since(a.at) < DUO_KEPT);
        if let Some(a) = asks.list.iter_mut().find(|a| a.id == id && a.device == device) {
            // The same phone again, maybe on a new connection: the answer goes there.
            a.phone = Arc::downgrade(phone);
            return a.answer.clone();
        }
        let Some(desktop) = live(&self.desktops).pop() else { return Some(no(id, RemoteRefusal::NoWindow, None)) };
        {
            let said = self.said.lock().unwrap();
            let has = |id: SessionId| said.projects.iter().flat_map(|p| &p.tabs).any(|t| t.session_id == id);
            if !said.duo {
                return Some(no(id, RemoteRefusal::Failed, Some("Kaava's window on the PC can't do this.".into())));
            }
            if !has(wish.tab) || wish.with.is_some_and(|w| w == wish.tab || !has(w)) {
                return Some(no(id, RemoteRefusal::NoSession, None));
            }
        }
        if !self.one_more(now) {
            return Some(no(id, RemoteRefusal::Limit, None));
        }
        asks.last += 1;
        let n = asks.last;
        asks.list.push(Ask { n, id: id.to_owned(), phone: Arc::downgrade(phone), device, tab: wish.tab, kind: wish.kind, at: now, answer: None });
        desktop.send(ServerMsg::DuoAsked { ask: n, session_id: wish.tab, with: wish.with, kind: wish.kind, text: wish.text.to_owned() });
        None
    }

    /// The desktop began ask `n`, or says `why` not: its phone is told, once.
    pub fn duo_taken(&self, n: u64, why: Option<&str>) -> Option<Begun> {
        let mut asks = self.duos.lock().unwrap();
        let a = asks.list.iter_mut().find(|a| a.n == n && a.answer.is_none())?;
        let m = match why {
            Some(w) => no(&a.id, RemoteRefusal::Failed, plain(w)),
            None => ServerMsg::DuoStarted { id: a.id.clone(), refused: None, why: None },
        };
        a.answer = Some(m.clone());
        if let Some(b) = a.phone.upgrade() {
            b.send(m);
        }
        let what = match a.kind {
            DuoKind::Critique => "a critique",
            DuoKind::Discuss => "a discussion",
        };
        let name = self.tab_name(a.tab).map(|n| format!(" in {n}")).unwrap_or_default();
        why.is_none().then(|| Begun { device: a.device.clone(), tab: a.tab, what: format!("{what}{name}") })
    }
}

/// The asks, as [`Desk`] keeps them.
pub type Kept = Mutex<Asks>;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn client() -> Arc<Backlog> {
        Arc::new(Backlog::new(1 << 20, 1 << 19))
    }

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

    fn window(duo: bool) -> kaava_ipc::RemoteWorkspace {
        serde_json::from_value(serde_json::json!({ "duo": duo, "projects": [{ "id": "p1", "name": "shop", "tabs": [{ "session_id": 3, "name": "a" }, { "session_id": 4, "name": "b" }] }] })).unwrap()
    }

    fn wish(tab: SessionId, with: Option<SessionId>, text: &str) -> Wish<'_> {
        Wish { tab, with, kind: DuoKind::Critique, text }
    }

    fn why(m: Option<ServerMsg>) -> RemoteRefusal {
        match m {
            Some(ServerMsg::DuoStarted { refused: Some(r), .. }) => r,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn it_reaches_the_desktop_once_and_is_answered_the_same_when_asked_again() {
        let (d, pc, ph, t) = (Desk::default(), client(), client(), Instant::now());
        d.tell(window(true), &pc);
        heard(&pc).await;
        let ask = |id: &str, dev: &str, at| d.duo_start(&ph, phone(dev), id, wish(3, Some(4), "Add a limit"), at);
        assert_eq!(ask("d1", "a", t), None);
        assert_eq!(ask("d1", "a", t), None, "a double tap");
        let asked = heard(&pc).await;
        assert_eq!((asked.len(), &asked[0]["type"], &asked[0]["session_id"], &asked[0]["with"], &asked[0]["text"]), (1, &"duo_asked".into(), &3.into(), &4.into(), &"Add a limit".into()));
        let n = asked[0]["ask"].as_u64().unwrap();
        assert_eq!(d.duo_taken(n + 1, None), None, "nobody asked that");
        assert_eq!(d.duo_taken(n, None), Some(Begun { device: phone("a"), tab: 3, what: "a critique in a".into() }));
        assert_eq!(d.duo_taken(n, None), None, "answered once");
        assert_eq!(heard(&ph).await, [serde_json::json!({ "type": "duo_started", "id": "d1" })]);
        // The answer was lost; it asks again on a new connection: told, and nothing begins.
        let new = client();
        let again = d.duo_start(&new, phone("a"), "d1", wish(3, Some(4), "Add a limit"), t + DUO_KEPT / 2);
        assert_eq!(again, Some(ServerMsg::DuoStarted { id: "d1".into(), refused: None, why: None }));
        assert!(heard(&pc).await.is_empty());
        // Another phone's id is its own.
        assert_eq!(ask("d1", "b", t), None);
        assert_eq!(heard(&pc).await.len(), 1);
    }

    #[tokio::test]
    async fn the_answer_goes_to_the_connection_that_asked_last() {
        let (d, pc, old, new, t) = (Desk::default(), client(), client(), client(), Instant::now());
        d.tell(window(true), &pc);
        assert_eq!(d.duo_start(&old, phone("a"), "d1", wish(3, None, "x"), t), None);
        assert_eq!(d.duo_start(&new, phone("a"), "d1", wish(3, None, "x"), t), None);
        let asked = heard(&pc).await;
        assert_eq!(asked.iter().filter(|m| m["type"] == "duo_asked").count(), 1);
        d.duo_taken(1, Some("Codex is still working. Start this once it is done."));
        assert!(heard(&old).await.is_empty());
        assert_eq!(heard(&new).await, [serde_json::json!({ "type": "duo_started", "id": "d1", "refused": "failed", "why": "Codex is still working. Start this once it is done." })]);
    }

    #[tokio::test]
    async fn what_is_refused_never_reaches_the_desktop() {
        let (d, pc, ph, t) = (Desk::default(), client(), client(), Instant::now());
        let ask = |id: &str, w: Wish<'_>| why(d.duo_start(&ph, phone("a"), id, w, t));
        assert_eq!(ask("d1", wish(3, None, "x")), RemoteRefusal::NoWindow);
        d.tell(window(false), &pc);
        assert_eq!(ask("d1", wish(3, None, "x")), RemoteRefusal::Failed, "an older window");
        d.tell(window(true), &pc);
        let long = "x".repeat(MAX_REVIEW_ASK + 1);
        for (id, w, r) in [
            ("", wish(3, None, "x"), RemoteRefusal::Bad),
            ("a b", wish(3, None, "x"), RemoteRefusal::Bad),
            ("d1", wish(3, None, " \n"), RemoteRefusal::Bad),
            ("d1", wish(3, None, "a\x1b[201~b"), RemoteRefusal::Bad),
            ("d1", wish(3, None, &long), RemoteRefusal::Bad),
            ("d1", wish(9, None, "x"), RemoteRefusal::NoSession),
            ("d1", wish(3, Some(9), "x"), RemoteRefusal::NoSession),
            ("d1", wish(3, Some(3), "x"), RemoteRefusal::NoSession),
        ] {
            assert_eq!(ask(id, w), r, "{id:?}");
        }
        assert!(heard(&pc).await.iter().all(|m| m["type"] != "duo_asked"));
        for n in 0..kaava_ipc::MAX_REMOTE_STARTS {
            assert_eq!(d.duo_start(&ph, phone("a"), &format!("n{n}"), wish(3, None, "x"), t), None);
        }
        assert_eq!(ask("last", wish(3, None, "x")), RemoteRefusal::Limit, "with the hour's other starts");
        assert_eq!(d.duo_start(&ph, phone("a"), "n0", wish(3, None, "x"), t), None, "one already asked is no other start");
    }

    #[test]
    fn a_reason_is_one_short_sentence_without_a_folder() {
        assert_eq!(plain("Codex is\u{1b} busy.").as_deref(), Some("Codex is busy."));
        assert_eq!(plain(&"x".repeat(1000)).map(|w| w.len()), Some(MAX_DUO_WHY));
        assert_eq!((plain(r"C:\Users\somebody is gone"), plain(" ")), (None, None));
    }
}
