//! Pairing a phone, on the supervisor's side (docs/plans/2026-11-27-phone-companion.md, §2.2,
//! CP5, Task 6; [`kaava_ipc::FEATURE_PHONE_PAIR`], only with `state.db`).
//!
//! The desktop asks ([`kaava_ipc::ClientMsg::PairStart`]); the bridge makes the offer and runs the
//! handshake (`kaava-bridge/src/pair.rs`); this hub passes each step between them over the
//! bridge's pipes ([`crate::bridge_host`]) and keeps what must last, sealed in `state.db`
//! (`state/phone.rs`): the PC's keys and the paired devices.
//!
//! - **The offer** belongs to the connection that asked: its secret and code go to it alone, and
//!   it ends `cancelled` if that connection closes first. The bridge owns its expiry, its tries
//!   and its single use.
//! - **Pair** sends the bridge the device to add, with an id this hub makes (`ph-` and 16 hex
//!   digits) and the name the user gave; the device is stored once the bridge says the phone was
//!   told (`ended: paired`). Nothing is stored before Pair (CP5).
//! - **Revoke** deletes the row and sends the bridge the list without it: the bridge closes that
//!   device's connection at once. **Unpair all** deletes every device and the PC's keys; the bridge
//!   makes new ones, so every offer and pairing made before is void.
//! - **The Tailscale check** (Task 7): a desktop asks ([`Hub::serve_check`]); the running bridge
//!   runs it, read-only, and its answer goes to every connection that asked since the last one.
//!   With Phone off nothing is checked: the answer is `off`. Never on a timer.
//! - Nothing here logs, and no secret is in an error.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
};

use anyhow::{Result, anyhow};
use kaava_ipc::{BridgeDevice, FromBridge, PairEnd, PairRefusal, ServeState, ServerMsg, Suite, ToBridge, phone_pair::MAX_DEVICES};
use tokio::sync::mpsc;

use crate::{
    bridge_host::{BridgeEvent, BridgeHost},
    backlog::Backlog,
    state::{Store, phone},
};

struct Offer {
    id: String,
    owner: Weak<Backlog>,
    /// The finished handshake's device, waiting for Pair.
    pending: Option<(Suite, String)>,
    /// Pair was pressed: the device the bridge was sent.
    confirming: Option<BridgeDevice>,
}

#[derive(Default)]
struct Inner {
    watchers: Vec<Weak<Backlog>>,
    offer: Option<Offer>,
    /// The connections waiting for the Tailscale check the bridge is running.
    serve_waiting: Vec<Weak<Backlog>>,
}

/// What the server shares for pairing.
pub struct Hub {
    store: Arc<Store>,
    bridge: Arc<BridgeHost>,
    state_dir: Option<PathBuf>,
    inner: Mutex<Inner>,
    /// Web Push (phone_push.rs, Task 10): each device's push in the list; Revoke and Unpair all
    /// delete its subscription.
    push: std::sync::OnceLock<Arc<crate::phone_push::Hub>>,
}

fn hex_id(prefix: &str) -> Result<String> {
    let mut b = [0u8; 8];
    crate::state::seal::random(&mut b)?;
    Ok(format!("{prefix}{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()))
}

fn same(w: &Weak<Backlog>, b: &Arc<Backlog>) -> bool {
    std::ptr::eq(w.as_ptr(), Arc::as_ptr(b))
}

impl Hub {
    /// A hub over `store`, telling `bridge`; it reads the bridge's events from `events` on a task
    /// of its own.
    pub fn start(store: Arc<Store>, bridge: Arc<BridgeHost>, state_dir: Option<PathBuf>, mut events: mpsc::UnboundedReceiver<BridgeEvent>) -> Arc<Self> {
        let hub = Arc::new(Hub { store, bridge, state_dir, inner: Mutex::default(), push: std::sync::OnceLock::new() });
        let weak = Arc::downgrade(&hub);
        tokio::spawn(async move {
            while let Some(e) = events.recv().await {
                let Some(hub) = weak.upgrade() else { break };
                hub.event(e).await;
            }
        });
        hub
    }

    /// Web Push's hub: its changes are published with the list (once).
    pub fn set_push(self: &Arc<Self>, push: Arc<crate::phone_push::Hub>) {
        let weak = Arc::downgrade(self);
        push.on_change(Box::new(move || {
            if let Some(hub) = weak.upgrade() {
                tokio::spawn(async move { hub.publish().await });
            }
        }));
        let _ = self.push.set(push);
    }

    /// The desktop's view of device `d`, with its push.
    fn info(&self, d: &phone::Device) -> kaava_ipc::DeviceInfo {
        kaava_ipc::DeviceInfo { push: self.push.get().and_then(|p| p.status(&d.id)), ..d.info() }
    }

    fn owner(&self, offer_id: &str) -> Option<Arc<Backlog>> {
        let i = self.inner.lock().unwrap();
        i.offer.as_ref().filter(|o| o.id == offer_id).and_then(|o| o.owner.upgrade())
    }

    fn end_offer(&self, offer_id: &str, reason: PairEnd) {
        let owner = {
            let mut i = self.inner.lock().unwrap();
            if !i.offer.as_ref().is_some_and(|o| o.id == offer_id) {
                return;
            }
            i.offer.take().and_then(|o| o.owner.upgrade())
        };
        if let Some(b) = owner {
            b.send(ServerMsg::PairEnded { offer_id: offer_id.to_owned(), reason });
        }
    }

    async fn devices(&self) -> Result<Vec<phone::Device>> {
        self.store.exec_async(|db| {
            let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only"))?;
            phone::list(db, &*wrap)
        })
        .await
    }

    /// Tells every watcher the list, and the bridge too.
    async fn publish(&self) {
        let Ok(list) = self.devices().await else { return };
        let _ = self.bridge.send(&ToBridge::Devices { devices: list.iter().map(phone::Device::bridge).collect() });
        let msg = ServerMsg::PhoneDevices { devices: list.iter().map(|d| self.info(d)).collect() };
        let watchers: Vec<_> = {
            let mut i = self.inner.lock().unwrap();
            i.watchers.retain(|w| w.strong_count() > 0);
            i.watchers.iter().filter_map(Weak::upgrade).collect()
        };
        for b in watchers {
            b.send(msg.clone());
        }
    }

    async fn event(&self, e: BridgeEvent) {
        match e {
            BridgeEvent::Started => {
                let keys = self
                    .store
                    .exec_async(|db| {
                        let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only"))?;
                        phone::keys(db, &*wrap)
                    })
                    .await
                    .ok()
                    .flatten();
                let (x25519, p256) = match keys {
                    Some((x, p)) => (Some(x), Some(p)),
                    None => (None, None),
                };
                let _ = self.bridge.send(&ToBridge::Keys { x25519, p256 });
                self.publish().await;
                // A check asked for while it was starting (Phone just turned on).
                let waiting = !self.inner.lock().unwrap().serve_waiting.is_empty();
                if waiting && !self.bridge.send(&ToBridge::ServeCheck) {
                    self.serve_answer(ServeState::Off, None, None);
                }
            }
            BridgeEvent::Stopped => {
                let id = self.inner.lock().unwrap().offer.as_ref().map(|o| o.id.clone());
                if let Some(id) = id {
                    self.end_offer(&id, PairEnd::Failed);
                }
                // A check in flight has no bridge to answer it: Phone is off (or paused).
                self.serve_answer(ServeState::Off, None, None);
            }
            BridgeEvent::Said(FromBridge::Serve { serve, port, moved_from }) => self.serve_answer(serve, Some(port), moved_from),
            BridgeEvent::Said(FromBridge::KeysMade { x25519, p256 }) => {
                let _ = self
                    .store
                    .exec_async(move |db| {
                        let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only"))?;
                        phone::set_keys(db, &*wrap, &x25519, &p256)
                    })
                    .await;
            }
            BridgeEvent::Said(FromBridge::Offer { offer_id, secret, code, expires_at }) => {
                if let Some(b) = self.owner(&offer_id) {
                    b.send(ServerMsg::PairOffer { offer_id, secret, code, expires_at, port: self.port() });
                } else {
                    // Its connection is gone: the offer goes with it.
                    let _ = self.bridge.send(&ToBridge::PairCancel { offer_id });
                }
            }
            BridgeEvent::Said(FromBridge::Pending { offer_id, sas, name, suite, public, until }) => {
                let owner = {
                    let mut i = self.inner.lock().unwrap();
                    match i.offer.as_mut().filter(|o| o.id == offer_id) {
                        Some(o) => {
                            o.pending = Some((suite, public));
                            o.owner.upgrade()
                        }
                        None => None,
                    }
                };
                match owner {
                    Some(b) => {
                        b.send(ServerMsg::PairPending { offer_id, sas, name, suite, until });
                    }
                    None => {
                        let _ = self.bridge.send(&ToBridge::PairCancel { offer_id });
                    }
                };
            }
            BridgeEvent::Said(FromBridge::Ended { offer_id, reason: PairEnd::Paired }) => {
                let device = {
                    let i = self.inner.lock().unwrap();
                    i.offer.as_ref().filter(|o| o.id == offer_id).and_then(|o| o.confirming.clone())
                };
                let Some(device) = device else { return };
                let stored = self
                    .store
                    .exec_async(move |db| {
                        let wrap = db.wrap().ok_or_else(|| anyhow!("state.db is read-only"))?;
                        phone::add(db, &*wrap, &device)
                    })
                    .await;
                // The desktop is told, then every watcher (and the bridge) gets the list as it is
                // kept: a device that wasn't stored is no device, and its connection closes.
                self.end_offer(&offer_id, if stored.is_ok() { PairEnd::Paired } else { PairEnd::Failed });
                self.publish().await;
            }
            BridgeEvent::Said(FromBridge::Ended { offer_id, reason }) => self.end_offer(&offer_id, reason),
            BridgeEvent::Said(FromBridge::Seen { device_id, at }) => {
                let seen = self.store.exec_async(move |db| phone::seen(db, &device_id, at)).await;
                if seen.is_ok_and(|s| s) {
                    self.publish().await;
                }
            }
        }
    }

    /// The bridge's loopback port, from its `bridge.json`.
    fn port(&self) -> Option<u16> {
        let text = std::fs::read_to_string(self.state_dir.as_ref()?.join("bridge.json")).ok()?;
        serde_json::from_str::<serde_json::Value>(&text).ok()?["port"].as_u64().and_then(|p| u16::try_from(p).ok())
    }

    /// `phone_devices`: the list now, and again on each change.
    pub fn watch(self: &Arc<Self>, b: &Arc<Backlog>) {
        {
            let mut i = self.inner.lock().unwrap();
            i.watchers.retain(|w| w.strong_count() > 0);
            if !i.watchers.iter().any(|w| same(w, b)) {
                i.watchers.push(Arc::downgrade(b));
            }
        }
        let (hub, b) = (Arc::clone(self), Arc::clone(b));
        tokio::spawn(async move {
            if let Ok(list) = hub.devices().await {
                b.send(ServerMsg::PhoneDevices { devices: list.iter().map(|d| hub.info(d)).collect() });
            }
        });
    }

    /// `pair_start`.
    pub fn pair_start(self: &Arc<Self>, b: &Arc<Backlog>) {
        let refuse = |reason| b.send(ServerMsg::PairRefused { reason, offer_id: None });
        if !self.bridge.running() {
            refuse(PairRefusal::Off);
            return;
        }
        let Ok(offer_id) = hex_id("po-") else {
            refuse(PairRefusal::Store);
            return;
        };
        let (hub, b) = (Arc::clone(self), Arc::clone(b));
        tokio::spawn(async move {
            let full = hub.store.exec_async(phone::count).await.map_or(true, |n| n >= MAX_DEVICES);
            if full {
                b.send(ServerMsg::PairRefused { reason: PairRefusal::Full, offer_id: None });
                return;
            }
            let old = hub.inner.lock().unwrap().offer.replace(Offer { id: offer_id.clone(), owner: Arc::downgrade(&b), pending: None, confirming: None });
            if let Some(o) = old
                && let Some(owner) = o.owner.upgrade()
            {
                owner.send(ServerMsg::PairEnded { offer_id: o.id, reason: PairEnd::Replaced });
            }
            if !hub.bridge.send(&ToBridge::PairStart { offer_id: offer_id.clone() }) {
                hub.end_offer(&offer_id, PairEnd::Failed);
            }
        });
    }

    /// `pair_confirm`: Pair, with the user's name for the device.
    pub fn pair_confirm(&self, b: &Arc<Backlog>, offer_id: String, name: String) {
        let refuse = |reason| b.send(ServerMsg::PairRefused { reason, offer_id: Some(offer_id.clone()) });
        let name = name.trim().to_owned();
        if !kaava_ipc::phone_pair::name_ok(&name) {
            refuse(PairRefusal::Name);
            return;
        }
        let device = {
            let mut i = self.inner.lock().unwrap();
            let Some(o) = i.offer.as_mut().filter(|o| o.id == offer_id && same(&o.owner, b) && o.confirming.is_none()) else {
                drop(i);
                refuse(PairRefusal::Unknown);
                return;
            };
            let Some((suite, public)) = o.pending.clone() else {
                drop(i);
                refuse(PairRefusal::Unknown);
                return;
            };
            let Ok(id) = hex_id("ph-") else {
                drop(i);
                refuse(PairRefusal::Store);
                return;
            };
            let d = BridgeDevice { id, name, suite, public };
            o.confirming = Some(d.clone());
            d
        };
        if !self.bridge.send(&ToBridge::PairConfirm { offer_id: offer_id.clone(), device }) {
            self.end_offer(&offer_id, PairEnd::Failed);
        }
    }

    /// `pair_cancel`, or the offer's connection closed.
    pub fn pair_cancel(&self, b: &Arc<Backlog>, offer_id: &str) {
        let mine = self.inner.lock().unwrap().offer.as_ref().is_some_and(|o| o.id == offer_id && same(&o.owner, b));
        if !mine {
            b.send(ServerMsg::PairRefused { reason: PairRefusal::Unknown, offer_id: Some(offer_id.to_owned()) });
            return;
        }
        if !self.bridge.send(&ToBridge::PairCancel { offer_id: offer_id.to_owned() }) {
            self.end_offer(offer_id, PairEnd::Cancelled);
        }
    }

    /// `phone_revoke`.
    pub fn revoke(self: &Arc<Self>, b: &Arc<Backlog>, device_id: String) {
        let (hub, b) = (Arc::clone(self), Arc::clone(b));
        tokio::spawn(async move {
            let id = device_id.clone();
            match hub.store.exec_async(move |db| phone::remove(db, &id)).await {
                Ok(true) => {
                    // Its push subscription went with its row: nothing is pushed to it after.
                    if let Some(p) = hub.push.get() {
                        p.revoked(&device_id);
                    }
                    hub.publish().await
                }
                Ok(false) => {
                    b.send(ServerMsg::PairRefused { reason: PairRefusal::NoDevice, offer_id: None });
                }
                Err(_) => {
                    b.send(ServerMsg::PairRefused { reason: PairRefusal::Store, offer_id: None });
                }
            }
        });
    }

    /// `phone_unpair_all`: every device, and new PC keys.
    pub fn unpair_all(self: &Arc<Self>, b: &Arc<Backlog>) {
        let (hub, b) = (Arc::clone(self), Arc::clone(b));
        tokio::spawn(async move {
            if hub.store.exec_async(phone::unpair_all).await.is_err() {
                b.send(ServerMsg::PairRefused { reason: PairRefusal::Store, offer_id: None });
                return;
            }
            if let Some(p) = hub.push.get() {
                p.forget_all();
            }
            let id = hub.inner.lock().unwrap().offer.as_ref().map(|o| o.id.clone());
            if let Some(id) = id {
                hub.end_offer(&id, PairEnd::Replaced);
            }
            // The list first (every connection closes), then new keys (every offer is void).
            hub.publish().await;
            let _ = hub.bridge.send(&ToBridge::Keys { x25519: None, p256: None });
        });
    }

    /// `phone_serve`: the Tailscale check, run by the bridge now (read-only). With no bridge, `off`
    /// at once. A check asked for while one runs waits for that one's answer.
    pub fn serve_check(&self, b: &Arc<Backlog>) {
        if !self.bridge.is_on() {
            b.send(ServerMsg::PhoneServe { serve: ServeState::Off, port: None, moved_from: None });
            return;
        }
        let first = {
            let mut i = self.inner.lock().unwrap();
            i.serve_waiting.retain(|w| w.strong_count() > 0);
            let first = i.serve_waiting.is_empty();
            if !i.serve_waiting.iter().any(|w| same(w, b)) {
                i.serve_waiting.push(Arc::downgrade(b));
            }
            first
        };
        // Phone was just turned on and the bridge isn't up yet: its start asks (`Started`).
        if first && self.bridge.running() && !self.bridge.send(&ToBridge::ServeCheck) {
            self.serve_answer(ServeState::Off, None, None);
        }
    }

    /// The check's answer, to every connection waiting for it.
    fn serve_answer(&self, serve: ServeState, port: Option<u16>, moved_from: Option<u16>) {
        let waiting: Vec<_> = std::mem::take(&mut self.inner.lock().unwrap().serve_waiting).iter().filter_map(Weak::upgrade).collect();
        for b in waiting {
            b.send(ServerMsg::PhoneServe { serve: serve.clone(), port, moved_from });
        }
    }

    /// A connection ended: its watch goes, and its offer.
    pub fn forget(&self, b: &Arc<Backlog>) {
        let offer = {
            let mut i = self.inner.lock().unwrap();
            i.watchers.retain(|w| w.strong_count() > 0 && !same(w, b));
            i.serve_waiting.retain(|w| w.strong_count() > 0 && !same(w, b));
            i.offer.as_ref().filter(|o| same(&o.owner, b) || o.owner.strong_count() == 0).map(|o| o.id.clone())
        };
        if let Some(id) = offer {
            let _ = self.bridge.send(&ToBridge::PairCancel { offer_id: id.clone() });
            self.inner.lock().unwrap().offer.take_if(|o| o.id == id);
        }
    }
}
