//! Push channels: ntfy and a webhook (the phone companion plan, Part 1; the review cards plan,
//! §B2–B6). Each is **off by default** and turned on alone, in Customize → Phone and push.
//!
//! - **Off is zero (gates N1, N5):** while no channel is on (or every one that is on is paused),
//!   [`Push`] holds no HTTP client, listens to no trigger (the feed keeps nothing and arms no timer)
//!   and starts no task. A channel turning on makes the client and adds the feed's sink; the last
//!   one turning off drops both.
//! - **What is sent** is [`levels::message`] of the tab's [`levels::Facts`], at the channel's level
//!   (Minimal by default), as [`ntfy::body`] or [`webhook::body`]: the bytes the preview shows.
//! - **Where:** only the channel's configured origin ([`egress::Allowed`]).
//! - **Rate:** [`channels::Rate`], per channel.
//! - **Failure (B2.7):** up to [`TRIES`] tries, with backoff, then the channel pauses with a
//!   "Failed" status until it is saved, switched on again, or a test goes through. Never a loop.
//! - **Secrets:** ntfy's token, the webhook's URL and its secret header value are key store entries
//!   (DPAPI), unwrapped for one send and dropped (zeroed). Nothing here logs.

pub mod channels;
pub mod egress;
pub mod levels;
pub mod ntfy;
// The Windows notification, shown by the supervisor (the review cards plan, Task 9): the toasts,
// their Windows side, and the Start-menu shortcut that names them.
pub mod shortcut;
pub mod toast;
pub mod triggers;
pub mod webhook;
pub mod webpush;
#[cfg(windows)]
pub mod win_toast;
pub mod words;

use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use kaava_ipc::{PushChannel, PushEdit, PushKeySlot, PushKind, PushLast, PushState, ServerMsg, SessionId, profiles::SecretText, push::Trigger};

use crate::{backlog::Backlog, environment::SecretValue, state::Store};
use channels::{Config, Rate};
use egress::{Allowed, Egress, Outcome};
use levels::{Event, Facts};

/// Tries per message (B2.7: at most 3).
pub const TRIES: usize = 3;
/// The waits between them.
pub const BACKOFF: [Duration; TRIES - 1] = [Duration::from_secs(2), Duration::from_secs(8)];

/// What the push channels need of the session manager.
pub trait Host: Send + Sync + 'static {
    /// Adds `sink` to the trigger feed (seeded with each tab's phase now); its token.
    fn watch_triggers(&self, sink: triggers::Sink) -> u64;
    fn unwatch_triggers(&self, token: u64);
    /// Tab `id`'s folder, key, edited files and latest tests' counts.
    fn push_facts(&self, id: SessionId) -> Option<TabFacts>;
}

/// What [`Host::push_facts`] tells.
#[derive(Debug, Clone, Default)]
pub struct TabFacts {
    pub cwd: Option<String>,
    pub key: Option<String>,
    pub files: Vec<String>,
    pub tests: Option<(u32, u32)>,
    /// What its agent waits for (the Spy's `ToolNow.waiting`: Claude's `waitingFor`), if anything.
    pub waiting: Option<String>,
    /// The lead's tool now (the Spy's `ToolNow.name`).
    pub tool: Option<String>,
    /// Its Remote Control link (CP13), already of `remote_link_matches`'s shape. Only the phone's
    /// push carries it (checked again at send), never in any words.
    pub link: Option<String>,
}

/// The desktop's chip for the tab whose key is `key`, from its saved layout's `chips`.
pub async fn chip(store: &Store, key: Option<String>) -> Option<u32> {
    let key = key?;
    store
        .exec_async(move |db| {
            let json: Option<String> = rusqlite::OptionalExtension::optional(db.conn().query_row("SELECT json FROM layouts WHERE client = 'desktop' AND project_path = ''", [], |r| r.get(0)))?;
            let v: Option<serde_json::Value> = json.and_then(|j| serde_json::from_str(&j).ok());
            Ok(v.and_then(|v| v["chips"][&key].as_u64()).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0))
        })
        .await
        .ok()
        .flatten()
}

struct Chan {
    cfg: Config,
    paused: bool,
    last: Option<PushLast>,
    rate: Rate,
}

impl Chan {
    /// It may send: on, not paused, and set up (ntfy: a topic; webhook: a URL).
    fn live(&self) -> bool {
        self.cfg.on && !self.paused && self.ready()
    }

    fn ready(&self) -> bool {
        match self.cfg.kind {
            PushKind::Ntfy => self.cfg.topic.is_some(),
            PushKind::Webhook => self.cfg.url_id.is_some(),
        }
    }
}

struct St {
    chans: Vec<Chan>,
    sink: Option<u64>,
    egress: Option<Arc<Egress>>,
    watchers: Vec<Weak<Backlog>>,
    rt: Option<tokio::runtime::Handle>,
}

/// The push channels.
pub struct Push {
    store: Arc<Store>,
    host: Arc<dyn Host>,
    st: Mutex<St>,
    me: Weak<Push>,
    backoff: Vec<Duration>,
    /// Sends started and not finished (tests: none while off).
    pub(crate) in_flight: std::sync::atomic::AtomicUsize,
}

const KINDS: [PushKind; 2] = [PushKind::Ntfy, PushKind::Webhook];

impl Push {
    /// Loads both channels' settings; turns on what was on. Called inside the runtime.
    pub async fn start(store: Arc<Store>, host: Arc<dyn Host>) -> anyhow::Result<Arc<Push>> {
        Self::start_with(store, host, BACKOFF.to_vec()).await
    }

    /// As [`Self::start`], with other waits between tries (tests).
    pub async fn start_with(store: Arc<Store>, host: Arc<dyn Host>, backoff: Vec<Duration>) -> anyhow::Result<Arc<Push>> {
        let cfgs = store.exec_async(|db| KINDS.iter().map(|k| channels::load(db, *k)).collect::<anyhow::Result<Vec<_>>>()).await?;
        let push = Arc::new_cyclic(|me| Push {
            store,
            host,
            st: Mutex::new(St { chans: cfgs.into_iter().map(|cfg| Chan { cfg, paused: false, last: None, rate: Rate::default() }).collect(), sink: None, egress: None, watchers: Vec::new(), rt: tokio::runtime::Handle::try_current().ok() }),
            me: me.clone(),
            backoff,
            in_flight: std::sync::atomic::AtomicUsize::new(0),
        });
        push.refresh();
        Ok(push)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether anything is listening, held or sending (tests: false while every channel is off).
    pub fn running(&self) -> bool {
        let st = self.lock();
        st.sink.is_some() || st.egress.is_some() || self.in_flight.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// Listens and holds a client exactly while some channel is live.
    fn refresh(&self) {
        let mut st = self.lock();
        let wanted = st.chans.iter().any(Chan::live);
        if wanted && st.sink.is_none() {
            let Ok(e) = Egress::new() else { return };
            st.egress = Some(Arc::new(e));
            let me = self.me.clone();
            drop(st);
            let token = self.host.watch_triggers(Arc::new(move |t| match me.upgrade() {
                Some(p) => {
                    p.spawn_deliver(t);
                    true
                }
                None => false,
            }));
            let mut st = self.lock();
            if st.sink.is_none() && st.chans.iter().any(Chan::live) {
                st.sink = Some(token);
                return;
            }
            drop(st);
            self.host.unwatch_triggers(token);
        } else if !wanted && st.sink.is_some() {
            let token = st.sink.take();
            st.egress = None;
            drop(st);
            if let Some(t) = token {
                self.host.unwatch_triggers(t);
            }
        } else if !wanted {
            st.egress = None;
        }
    }

    /// The sink's work, off the sessions' lock.
    fn spawn_deliver(&self, t: Trigger) {
        let Some(rt) = self.lock().rt.clone() else { return };
        let Some(me) = self.me.upgrade() else { return };
        rt.spawn(async move { me.deliver(t).await });
    }

    /// Tab `t`'s message through every live channel, each at its level and within its rate.
    async fn deliver(self: Arc<Self>, t: Trigger) {
        let Some(tab) = self.host.push_facts(t.session_id) else { return };
        // ntfy's and the webhook's words stay as they were: the tool is the phone's (ACP plan §2.7).
        let facts = Facts { project: words::folder_name(tab.cwd.as_deref()), chip: chip(&self.store, tab.key).await, files: tab.files, tests: tab.tests, ..Facts::default() };
        let kinds: Vec<PushKind> = {
            let mut st = self.lock();
            let (h, m) = crate::state::keys::local_hour_minute(t.at as i64);
            let minute = (h * 60 + m) as u16;
            // Quiet hours drop it (B2.4: not queued), before the rate counts it.
            st.chans.iter_mut().filter(|c| c.live() && !channels::is_quiet(c.cfg.quiet, minute)).filter_map(|c| c.rate.take(Some(&facts.project), t.at).then_some(c.cfg.kind)).collect()
        };
        for kind in kinds {
            Arc::clone(&self).send(kind, Event::Trigger(t.kind), facts.clone(), t.at).await;
        }
    }

    /// One message through channel `kind`, with its tries; its status after.
    async fn send(self: Arc<Self>, kind: PushKind, event: Event, facts: Facts, at: u64) -> Outcome {
        use std::sync::atomic::Ordering;
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        let out = self.try_send(kind, event, &facts, at).await;
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let now = crate::agents::clock::now_ms();
        {
            let mut st = self.lock();
            if let Some(c) = st.chans.iter_mut().find(|c| c.cfg.kind == kind) {
                match out {
                    Outcome::Sent(_) => {
                        c.last = Some(PushLast { state: PushState::Sent, at: now, detail: None });
                        c.paused = false;
                    }
                    o => {
                        c.last = Some(PushLast { state: PushState::Failed, at: now, detail: Some(o.words()) });
                        c.paused = true;
                    }
                }
            }
        }
        self.refresh();
        self.broadcast();
        out
    }

    async fn try_send(&self, kind: PushKind, event: Event, facts: &Facts, at: u64) -> Outcome {
        let (cfg, egress) = {
            let st = self.lock();
            let Some(c) = st.chans.iter().find(|c| c.cfg.kind == kind) else { return Outcome::Refused };
            (c.cfg.clone(), st.egress.clone())
        };
        let Some(egress) = egress else { return Outcome::Refused };
        let m = levels::message(event, facts, cfg.level);
        let mut last = Outcome::Refused;
        for attempt in 0..TRIES {
            if attempt > 0 {
                tokio::time::sleep(self.backoff.get(attempt - 1).copied().unwrap_or_default()).await;
                // Turned off meanwhile: nothing more is sent.
                if !self.lock().chans.iter().any(|c| c.cfg.kind == kind && c.cfg.on) {
                    return last;
                }
            }
            let Some((allowed, req)) = self.request(&cfg, &m, at).await else { return Outcome::Refused };
            last = egress.post(&allowed, req).await;
            if !last.retry() {
                break;
            }
        }
        last
    }

    /// The request for `m` through `cfg`, its secrets unwrapped for it; `None` if it can't be made.
    async fn request(&self, cfg: &Config, m: &levels::Message, at: u64) -> Option<(Allowed, egress::Request)> {
        let (key_id, url_id) = (cfg.key_id, cfg.url_id);
        let (key, url) = self
            .store
            .exec_async(move |db| {
                let wrap = db.wrap().ok_or_else(|| anyhow::anyhow!("no key store"))?;
                let get = |db: &mut crate::state::Db, id: Option<i64>| id.and_then(|id| crate::state::secrets::unseal(db, &*wrap, id).ok());
                let key = get(db, key_id);
                let url = get(db, url_id);
                Ok((key, url))
            })
            .await
            .ok()?;
        match cfg.kind {
            PushKind::Ntfy => {
                let server = egress::check_url(&cfg.url).ok()?;
                let topic = cfg.topic.as_deref().filter(|t| ntfy::is_topic(t))?;
                Some((Allowed::of(&server), ntfy::request(&server, topic, m, key)))
            }
            PushKind::Webhook => {
                let url = egress::check_url(url?.as_str()).ok()?;
                Some((Allowed::of(&url), webhook::request(&url, m, at, cfg.header.as_deref(), key)))
            }
        }
    }

    /// Both channels for a client, with their previews.
    pub fn channels_msg(&self) -> ServerMsg {
        let st = self.lock();
        let now = crate::agents::clock::now_ms();
        let channels = st
            .chans
            .iter()
            .map(|c| {
                let m = levels::message(Event::Trigger(kaava_ipc::TriggerKind::Done), &levels::sample(), c.cfg.level);
                let preview = match c.cfg.kind {
                    PushKind::Ntfy => ntfy::body(c.cfg.topic.as_deref().unwrap_or("kaava-…"), &m),
                    PushKind::Webhook => webhook::body(&m, now),
                };
                PushChannel {
                    kind: c.cfg.kind,
                    on: c.cfg.on,
                    level: c.cfg.level,
                    url: c.cfg.url.clone(),
                    topic: c.cfg.topic.clone(),
                    header: c.cfg.header.clone(),
                    key_set: c.cfg.key_id.is_some(),
                    url_set: c.cfg.url_id.is_some(),
                    paused: c.paused,
                    last: c.last.clone(),
                    quiet: c.cfg.quiet,
                    preview,
                }
            })
            .collect();
        ServerMsg::PushChannels { channels }
    }

    /// `backlog`'s connection is told both channels now and on each change.
    pub fn watch(&self, backlog: &Arc<Backlog>) {
        let msg = self.channels_msg();
        let mut st = self.lock();
        st.watchers.retain(|w| w.strong_count() > 0);
        if !st.watchers.iter().any(|w| std::ptr::eq(w.as_ptr(), Arc::as_ptr(backlog))) {
            st.watchers.push(Arc::downgrade(backlog));
        }
        drop(st);
        backlog.send(msg);
    }

    /// A connection closed.
    pub fn forget(&self, backlog: &Arc<Backlog>) {
        self.lock().watchers.retain(|w| w.strong_count() > 0 && !std::ptr::eq(w.as_ptr(), Arc::as_ptr(backlog)));
    }

    fn broadcast(&self) {
        let msg = self.channels_msg();
        let watchers: Vec<Arc<Backlog>> = self.lock().watchers.iter().filter_map(Weak::upgrade).collect();
        for b in watchers {
            b.send(msg.clone());
        }
    }

    async fn persist(&self, kind: PushKind) -> Result<(), String> {
        let cfg = self.lock().chans.iter().find(|c| c.cfg.kind == kind).map(|c| c.cfg.clone()).ok_or("no such channel")?;
        self.store.exec_async(move |db| channels::save(db, &cfg)).await.map_err(|_| "the setting could not be saved".to_owned())
    }

    /// Changes a channel ([`kaava_ipc::ClientMsg::PushSave`]).
    pub async fn save(&self, e: PushEdit) -> Result<(), String> {
        {
            let mut st = self.lock();
            let c = st.chans.iter_mut().find(|c| c.cfg.kind == e.kind).ok_or("no such channel")?;
            let mut cfg = c.cfg.clone();
            cfg.level = e.level;
            if let Some(q) = e.quiet {
                cfg.quiet = channels::check_quiet(q);
            }
            match e.kind {
                PushKind::Ntfy => {
                    if let Some(u) = &e.url {
                        let u = egress::check_url(u)?;
                        cfg.url = u.as_str().trim_end_matches('/').to_owned();
                    }
                    if cfg.topic.is_none() || e.new_topic {
                        cfg.topic = Some(ntfy::new_topic());
                    }
                }
                PushKind::Webhook => {
                    if let Some(h) = &e.header {
                        cfg.header = if h.trim().is_empty() {
                            None
                        } else {
                            webhook::check_header(h.trim())?;
                            Some(h.trim().to_owned())
                        };
                    }
                    if e.on && cfg.url_id.is_none() {
                        return Err("set the webhook's URL first".into());
                    }
                }
            }
            if e.on && !c.cfg.on {
                // Switched on again: a failure's pause is over.
                c.paused = false;
            }
            cfg.on = e.on;
            if !e.on {
                c.paused = false;
            }
            c.cfg = cfg;
        }
        let saved = self.persist(e.kind).await;
        self.refresh();
        self.broadcast();
        saved
    }

    /// Sets or removes one of a channel's keys ([`kaava_ipc::ClientMsg::PushKey`]).
    pub async fn key(&self, kind: PushKind, slot: PushKeySlot, value: Option<SecretText>) -> Result<(), String> {
        let host = match (kind, slot, &value) {
            (PushKind::Ntfy, PushKeySlot::Url, _) => return Err("ntfy's URL is its server, not a key".into()),
            (PushKind::Webhook, PushKeySlot::Url, Some(v)) => Some(Allowed::of(&egress::check_url(v.as_str())?).host().to_owned()),
            _ => None,
        };
        let name = match (kind, slot) {
            (PushKind::Ntfy, _) => "ntfy access token",
            (PushKind::Webhook, PushKeySlot::Url) => "Webhook URL",
            (PushKind::Webhook, PushKeySlot::Token) => "Webhook secret header",
        };
        let old = {
            let st = self.lock();
            let c = st.chans.iter().find(|c| c.cfg.kind == kind).ok_or("no such channel")?;
            if slot == PushKeySlot::Url { c.cfg.url_id } else { c.cfg.key_id }
        };
        let value = value.map(|v| SecretValue::new(v.as_str().to_owned()));
        let new_id = self
            .store
            .exec_async(move |db| {
                let wrap = db.wrap().ok_or_else(|| anyhow::anyhow!("no key store"))?;
                let id = match &value {
                    Some(v) => Some(crate::state::secrets::set(db, &*wrap, name, v.as_str())?.id),
                    None => None,
                };
                if let Some(old) = old {
                    crate::state::secrets::delete(db, old)?;
                }
                Ok(id)
            })
            .await
            .map_err(|e| {
                // The key store's refusals never quote the value.
                format!("the key was not saved: {e}")
            })?;
        {
            let mut st = self.lock();
            if let Some(c) = st.chans.iter_mut().find(|c| c.cfg.kind == kind) {
                if slot == PushKeySlot::Url {
                    c.cfg.url_id = new_id;
                    c.cfg.url = host.unwrap_or_default();
                    if new_id.is_none() {
                        c.cfg.on = false;
                    }
                } else {
                    c.cfg.key_id = new_id;
                }
                c.paused = false;
            }
        }
        let saved = self.persist(kind).await;
        self.refresh();
        self.broadcast();
        saved
    }

    /// Send test ([`kaava_ipc::ClientMsg::PushTest`]): only through a channel that is on.
    pub async fn test(&self, kind: PushKind) -> Result<(), String> {
        {
            let mut st = self.lock();
            let c = st.chans.iter_mut().find(|c| c.cfg.kind == kind).ok_or("no such channel")?;
            if !c.cfg.on {
                return Err("turn the channel on first: nothing is sent while it is off".into());
            }
            if !c.ready() {
                return Err("set the webhook's URL first".into());
            }
            if !c.rate.take(None, crate::agents::clock::now_ms()) {
                return Err("30 messages this hour already: try later".into());
            }
            // A test may lift a failure's pause: the client is made for it.
            c.paused = false;
        }
        self.refresh();
        let me = self.me.upgrade().ok_or("stopping")?;
        me.send(kind, Event::Test, Facts::default(), crate::agents::clock::now_ms()).await;
        Ok(())
    }
}
