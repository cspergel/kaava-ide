//! Web Push to the installed phone app, on the supervisor's side (docs/plans/2026-11-27-phone-companion.md,
//! CP8, §2.8, Task 10; [`kaava_ipc::FEATURE_PHONE_PUSH`], only with `state.db`).
//!
//! - **The subscription** comes from the phone over the encrypted channel: the bridge passes
//!   [`kaava_ipc::ClientMsg::PhonePush`] on only from a channel whose handshake proved a paired
//!   device, named by the bridge, and the supervisor takes it from the bridge's role only
//!   (`server.rs`). It is kept only for a device that is paired now, only for an endpoint on the push
//!   services' list ([`webpush::endpoint`]), with keys of their shape; sealed in `state.db`
//!   (`state/phone.rs`).
//! - **What is sent:** the trigger feed's Done, Needs you (after 60 s) and Failed, as the other push
//!   channels are, at Minimal, after a dot of their kind's colour ([`coloured`]): the words "App · S02 Done" and the session's number
//!   ([`kaava_ipc::PushPayload`]), encrypted to the subscription (RFC 8291) and signed with the PC's
//!   VAPID key (RFC 8292), through the supervisor's one HTTP client (`notify/egress.rs`), to the
//!   endpoint's origin only. Per device, the channels' rate: one per project per 2 minutes, 30 an
//!   hour; a repeat is dropped, never queued. Up to 3 tries, as the channels. A push service's 404 or
//!   410 (the subscription is gone) deletes it.
//! - **A Needs you** (the ACP plan's §2.7, phone approvals) also names what it waits for and the
//!   lead's tool, from the Spy ("App · S03 needs you · Bash"; a tool name not of
//!   [`kaava_ipc::push_tool_ok`]'s shape is left out), and carries the session's Remote Control link
//!   (`link`, never shown) only when it passes [`kaava_ipc::bridge::remote_link_matches`] here, at
//!   send time. The command is never in a push: the phone shows it inside the app, over the channel.
//!   Kaava answers nothing: the phone's tap only opens the link.
//! - **The skip switch** ([`kaava_ipc::PushOp::SkipLinked`], per device, off by default): while on,
//!   that device gets no Needs you for a session with a link (Claude's own push covers the dialog).
//! - **Off is zero:** while Phone is off or no device has a subscription there is no HTTP client, no
//!   sink on the trigger feed and no task.
//! - **Revoke and Unpair all** delete the device's subscription (`state/phone.rs`, then
//!   [`Hub::forget`]): nothing is sent to it after.
//! - Nothing here logs; an endpoint (a capability) is never in a message or an error.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow};
use kaava_ipc::{DevicePush, PairRefusal, PhonePush, PhonePushRefusal, PhonePushState, PushLast, PushLevel, PushOp, PushPayload, PushState, PushSubscription, ServerMsg, TriggerKind, bridge::remote_link_matches, push::Trigger};

use crate::{
    backlog::Backlog,
    notify::{
        self, BACKOFF, Host, TRIES,
        channels::Rate,
        egress::{Allowed, Egress, Outcome},
        levels::{self, Event, Facts},
        webpush::{self, Keys, Urgency, Vapid},
        words,
    },
    state::{Store, phone},
};

/// `words` with their kind's colour before them, as the page has it: a notification has no colour of
/// its own on a phone.
fn coloured(kind: TriggerKind, words: &str) -> String {
    let mark = match kind {
        TriggerKind::Done => "\u{1f7e2}",
        TriggerKind::NeedsYou => "\u{1f7e0}",
        TriggerKind::Failed => "\u{1f534}",
        TriggerKind::Unknown => return words.to_owned(),
    };
    format!("{mark} {words}")
}

struct Sub {
    sub: PushSubscription,
    since: u64,
    rate: Rate,
    last: Option<PushLast>,
}

#[derive(Default)]
struct St {
    subs: BTreeMap<String, Sub>,
    /// The devices whose skip switch is on (`state/phone.rs`'s `skip_linked`).
    skip: std::collections::BTreeSet<String>,
    /// Phone is on (the `phone` setting).
    phone: bool,
    sink: Option<u64>,
    egress: Option<Arc<Egress>>,
}

/// Web Push's hub.
pub struct Hub {
    store: Arc<Store>,
    host: Arc<dyn Host>,
    st: Mutex<St>,
    me: Weak<Hub>,
    rt: Option<tokio::runtime::Handle>,
    backoff: Vec<Duration>,
    /// A test process: an endpoint may be plain `http` to 127.0.0.1 (a stand-in push service).
    test: bool,
    /// Told when a device's push changes (the desktop's list).
    on_change: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Sends started and not finished.
    pub(crate) in_flight: AtomicUsize,
}

impl Hub {
    /// Loads the kept subscriptions; listens if Phone is `phone`. Called inside the runtime.
    pub async fn start(store: Arc<Store>, host: Arc<dyn Host>, phone_on: bool) -> Result<Arc<Self>> {
        Self::start_with(store, host, phone_on, BACKOFF.to_vec(), crate::state::guard::test_mode()).await
    }

    /// As [`Self::start`], with other waits between tries, and whether loopback endpoints are a test's.
    pub async fn start_with(store: Arc<Store>, host: Arc<dyn Host>, phone_on: bool, backoff: Vec<Duration>, test: bool) -> Result<Arc<Self>> {
        let (kept, skip) = store
            .exec_async(|db| {
                let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only"))?;
                Ok((phone::push_list(db, &*wrap)?, phone::skip_linked(db)?))
            })
            .await?;
        let subs = kept.into_iter().map(|(id, sub, since)| (id, Sub { sub, since, rate: Rate::default(), last: None })).collect();
        let hub = Arc::new_cyclic(|me| Hub { store, host, st: Mutex::new(St { subs, skip, phone: phone_on, sink: None, egress: None }), me: me.clone(), rt: tokio::runtime::Handle::try_current().ok(), backoff, test, on_change: OnceLock::new(), in_flight: AtomicUsize::new(0) });
        hub.refresh();
        Ok(hub)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `f` is called when a device's push changes (once; the pairing hub's publish).
    pub fn on_change(&self, f: Box<dyn Fn() + Send + Sync>) {
        let _ = self.on_change.set(f);
    }

    fn changed(&self) {
        if let Some(f) = self.on_change.get() {
            f();
        }
    }

    /// Whether anything is listening, held or sending (tests: false while off).
    pub fn running(&self) -> bool {
        let st = self.lock();
        st.sink.is_some() || st.egress.is_some() || self.in_flight.load(Ordering::SeqCst) > 0
    }

    /// Phone turned on or off.
    pub fn set_phone(&self, on: bool) {
        self.lock().phone = on;
        self.refresh();
    }

    /// Listens and holds a client exactly while Phone is on and some device has a subscription.
    fn refresh(&self) {
        let mut st = self.lock();
        let wanted = st.phone && !st.subs.is_empty();
        if wanted && st.sink.is_none() {
            let Ok(e) = Egress::new() else { return };
            st.egress = Some(Arc::new(e));
            let me = self.me.clone();
            drop(st);
            let token = self.host.watch_triggers(Arc::new(move |t| match me.upgrade() {
                Some(h) => {
                    h.spawn_deliver(t);
                    true
                }
                None => false,
            }));
            let mut st = self.lock();
            if st.sink.is_none() && st.phone && !st.subs.is_empty() {
                st.sink = Some(token);
                return;
            }
            drop(st);
            self.host.unwatch_triggers(token);
        } else if !wanted {
            let token = st.sink.take();
            st.egress = None;
            drop(st);
            if let Some(t) = token {
                self.host.unwatch_triggers(t);
            }
        }
    }

    /// Device `id`'s push, for the desktop's list.
    pub fn status(&self, id: &str) -> Option<DevicePush> {
        self.lock().subs.get(id).map(|s| DevicePush { since: s.since, last: s.last.clone() })
    }

    /// Device `id` was revoked: its subscription goes (the row went with the device's).
    pub fn forget(&self, id: &str) {
        self.lock().subs.remove(id);
        self.refresh();
    }

    /// Unpair all: every subscription goes.
    pub fn forget_all(&self) {
        let mut st = self.lock();
        st.subs.clear();
        st.skip.clear();
        drop(st);
        self.refresh();
    }

    /// Device `id` was revoked (the pairing hub's): its subscription and its skip switch went with
    /// its row.
    pub fn revoked(&self, id: &str) {
        self.lock().skip.remove(id);
        self.forget(id);
    }

    async fn vapid(&self) -> Result<Vapid> {
        let mut secret = self
            .store
            .exec_async(|db| {
                let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only"))?;
                phone::vapid(db, &*wrap)
            })
            .await?;
        let v = Vapid::from_secret(&secret);
        crate::environment::zero_bytes(&mut secret);
        v
    }

    /// [`kaava_ipc::ClientMsg::PhonePush`], from the bridge's role with a valid device (`server.rs`
    /// checked both): the answer goes to `b`.
    pub async fn op(&self, b: &Arc<Backlog>, p: PhonePush) {
        let skip_of = |me: &Self, id: Option<&str>| id.is_some_and(|id| me.lock().skip.contains(id));
        let dev_id = p.device.as_ref().map(|d| d.id.clone());
        let reply = |on: bool, refused: Option<PhonePushRefusal>, key: String| {
            b.send(ServerMsg::PhonePush(PhonePushState { key, on, refused, skip_linked: skip_of(self, dev_id.as_deref()) }));
        };
        let key = match self.vapid().await {
            Ok(v) => v.public_b64(),
            Err(_) => return reply(false, Some(PhonePushRefusal::Store), String::new()),
        };
        let Some(device) = p.device else { return reply(false, Some(PhonePushRefusal::Device), key) };
        let id = device.id.clone();
        let paired = {
            let id = id.clone();
            self.store.exec_async(move |db| phone::paired(db, &id)).await
        };
        match paired {
            Ok(true) => {}
            Ok(false) => return reply(false, Some(PhonePushRefusal::Device), key),
            Err(_) => return reply(false, Some(PhonePushRefusal::Store), key),
        }
        let on_now = |me: &Self| me.lock().subs.contains_key(&id);
        match p.op {
            PushOp::State => reply(on_now(self), None, key),
            PushOp::SkipLinked => {
                let Some(on) = p.skip_linked else { return reply(on_now(self), Some(PhonePushRefusal::Shape), key) };
                let kept = {
                    let id = id.clone();
                    self.store.exec_async(move |db| phone::set_skip_linked(db, &id, on)).await
                };
                match kept {
                    Ok(true) => {
                        let mut st = self.lock();
                        if on {
                            st.skip.insert(id.clone());
                        } else {
                            st.skip.remove(&id);
                        }
                        drop(st);
                        reply(on_now(self), None, key)
                    }
                    Ok(false) => reply(false, Some(PhonePushRefusal::Device), key),
                    Err(_) => reply(on_now(self), Some(PhonePushRefusal::Store), key),
                }
            }
            PushOp::Unsubscribe => {
                let gone = {
                    let id = id.clone();
                    self.store.exec_async(move |db| phone::push_remove(db, &id)).await
                };
                self.forget(&id);
                self.changed();
                reply(false, gone.err().map(|_| PhonePushRefusal::Store), key)
            }
            PushOp::Subscribe => {
                let Some(sub) = p.subscription else { return reply(on_now(self), Some(PhonePushRefusal::Shape), key) };
                if let Err(r) = webpush::endpoint(&sub.endpoint, self.test).and_then(|_| Keys::decode(&sub.p256dh, &sub.auth).map(|_| ())) {
                    return reply(on_now(self), Some(r), key);
                }
                let kept = {
                    let (id, sub) = (id.clone(), sub.clone());
                    self.store
                        .exec_async(move |db| {
                            let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only"))?;
                            phone::push_set(db, &*wrap, &id, &sub)
                        })
                        .await
                };
                match kept {
                    Ok(Some(since)) => {
                        self.lock().subs.insert(id.clone(), Sub { sub, since, rate: Rate::default(), last: None });
                        self.refresh();
                        self.changed();
                        reply(true, None, key)
                    }
                    Ok(None) => reply(false, Some(PhonePushRefusal::Device), key),
                    Err(_) => reply(on_now(self), Some(PhonePushRefusal::Store), key),
                }
            }
        }
    }

    /// Send test ([`kaava_ipc::ClientMsg::PhonePushTest`]): the desktop is told the device's new
    /// status (`on_change`), or why nothing was sent.
    pub async fn test(&self, b: &Arc<Backlog>, device_id: &str) {
        let refuse = |reason| {
            b.send(ServerMsg::PairRefused { reason, offer_id: None });
        };
        enum Go {
            Off,
            NoSub,
            Rate,
            Send,
        }
        let go = {
            let mut st = self.lock();
            let now = crate::agents::clock::now_ms();
            match (st.phone, st.subs.get_mut(device_id)) {
                (false, _) => Go::Off,
                (true, None) => Go::NoSub,
                (true, Some(s)) => {
                    if s.rate.take(None, now) {
                        Go::Send
                    } else {
                        s.last = Some(PushLast { state: PushState::Failed, at: now, detail: Some("30 messages this hour already: try later".into()) });
                        Go::Rate
                    }
                }
            }
        };
        match go {
            Go::Off => return refuse(PairRefusal::Off),
            Go::NoSub => {
                let id = device_id.to_owned();
                let known = self.store.exec_async(move |db| phone::paired(db, &id)).await;
                return refuse(if known.unwrap_or(false) { PairRefusal::NoPush } else { PairRefusal::NoDevice });
            }
            Go::Rate => return self.changed(),
            Go::Send => {}
        }
        let m = levels::message(Event::Test, &Facts::default(), PushLevel::Minimal);
        self.send(device_id, &PushPayload::words(m.title, m.text, None), Urgency::Normal).await;
    }

    fn spawn_deliver(&self, t: Trigger) {
        let Some(rt) = self.rt.clone() else { return };
        let Some(me) = self.me.upgrade() else { return };
        rt.spawn(async move { me.deliver(t).await });
    }

    /// The payload for trigger `t`: the Minimal words and the session; for a Needs you, also what
    /// it waits for, the tool its words name, and the session's link if it passes the check now.
    /// Nothing else (no command, path, title or prompt).
    pub async fn payload(&self, t: &Trigger) -> Option<PushPayload> {
        let tab = self.host.push_facts(t.session_id)?;
        let (project, chip) = (words::folder_name(tab.cwd.as_deref()), notify::chip(&self.store, tab.key).await);
        if t.kind == TriggerKind::NeedsYou {
            let (body, kind, tool) = words::needs_you(&project, chip, tab.waiting.as_deref(), tab.tool.as_deref());
            // Checked again here, whatever kept it: only Remote Control's own shape is ever sent.
            let link = tab.link.filter(|l| remote_link_matches(l));
            return Some(PushPayload { title: "Kaava".into(), body: coloured(t.kind, &body), session: Some(t.session_id), tool, kind, link });
        }
        let m = levels::message(Event::Trigger(t.kind), &Facts { project, chip, ..Facts::default() }, PushLevel::Minimal);
        Some(PushPayload::words(m.title, coloured(t.kind, &m.text), Some(t.session_id)))
    }

    /// Trigger `t` to every device with a subscription, each within its rate.
    async fn deliver(self: Arc<Self>, t: Trigger) {
        let Some(payload) = self.payload(&t).await else { return };
        let project = self.host.push_facts(t.session_id).map(|f| words::folder_name(f.cwd.as_deref())).unwrap_or_default();
        let devices: Vec<String> = {
            let mut st = self.lock();
            if !st.phone {
                return;
            }
            // The skip switch: a device that asked gets no Needs you that Claude's own push covers.
            let covered = t.kind == TriggerKind::NeedsYou && payload.link.is_some();
            let St { subs, skip, .. } = &mut *st;
            subs.iter_mut().filter(|(id, _)| !(covered && skip.contains(*id))).filter_map(|(id, s)| s.rate.take(Some(&project), t.at).then(|| id.clone())).collect()
        };
        let urgency = if t.kind == TriggerKind::Done { Urgency::Normal } else { Urgency::High };
        for id in devices {
            self.send(&id, &payload, urgency).await;
        }
    }

    /// One push to device `id`, with its tries; its status after.
    async fn send(&self, id: &str, payload: &PushPayload, urgency: Urgency) -> Outcome {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        let out = self.try_send(id, payload, urgency).await;
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let now = crate::agents::clock::now_ms();
        let gone = matches!(out, Outcome::Status(404 | 410));
        {
            let mut st = self.lock();
            if let Some(s) = st.subs.get_mut(id) {
                s.last = Some(match out {
                    Outcome::Sent(_) => PushLast { state: PushState::Sent, at: now, detail: None },
                    o => PushLast { state: PushState::Failed, at: now, detail: Some(o.words()) },
                });
            }
        }
        if gone {
            // The push service no longer has this subscription: the phone turns alerts on again.
            let id2 = id.to_owned();
            let _ = self.store.exec_async(move |db| phone::push_remove(db, &id2)).await;
            self.forget(id);
        }
        self.changed();
        out
    }

    async fn try_send(&self, id: &str, payload: &PushPayload, urgency: Urgency) -> Outcome {
        let (sub, egress) = {
            let st = self.lock();
            let Some(s) = st.subs.get(id) else { return Outcome::Refused };
            (s.sub.clone(), st.egress.clone())
        };
        let Some(egress) = egress else { return Outcome::Refused };
        // Checked again at each send: a subscription is only ever to a push service.
        let Ok(url) = webpush::endpoint(&sub.endpoint, self.test) else { return Outcome::Refused };
        let Ok(keys) = Keys::decode(&sub.p256dh, &sub.auth) else { return Outcome::Refused };
        let Ok(vapid) = self.vapid().await else { return Outcome::Refused };
        let plain = serde_json::to_vec(payload).expect("a payload serializes");
        let allowed = Allowed::of(&url);
        let mut last = Outcome::Refused;
        for attempt in 0..TRIES {
            if attempt > 0 {
                tokio::time::sleep(self.backoff.get(attempt - 1).copied().unwrap_or_default()).await;
                // Revoked, or Phone turned off, meanwhile: nothing more is sent.
                let st = self.lock();
                if !st.phone || !st.subs.contains_key(id) {
                    return last;
                }
            }
            // A fresh key and salt for every try (RFC 8291: never reused).
            let Ok(body) = webpush::encrypt(&keys, &plain) else { return Outcome::Refused };
            let now_s = crate::agents::clock::now_ms() / 1000;
            last = egress.post(&allowed, webpush::request(&url, body, &vapid, now_s, urgency)).await;
            if !last.retry() {
                break;
            }
        }
        last
    }
}
