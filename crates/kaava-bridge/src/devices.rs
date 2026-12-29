//! The PC's side of pairing, in memory (the plan's §2.2 and §2.3): its static keys, the paired
//! devices, and the pairing offer, all given by the supervisor over the bridge's stdin
//! ([`kaava_ipc::ToBridge`]) and kept sealed in its `state.db`; what happens is told back on stdout
//! ([`kaava_ipc::FromBridge`]). Nothing here is written to disk, and nothing here logs.
//!
//! - **The device list** is the only grant: a connection's handshake must prove a static key in it
//!   ([`Pc::device_for`]), and a connection whose device leaves it (Revoke, Unpair all) is closed at
//!   once: [`Pc::listed`] is checked at every frame both ways, and [`Pc::revoked`] wakes each
//!   connection the moment the list changes.
//! - **New keys** (Unpair all) void every offer.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use kaava_ipc::{BridgeDevice, FromBridge, PairEnd, PhoneDevice, SecretB64, Suite, ToBridge};
use tokio::sync::{Notify, broadcast, mpsc, watch};
use zeroize::Zeroizing;

use crate::{
    noise::{self, Mode},
    pair::{Pairing, Pending, Refused},
};

/// A pairing's end, to the phone that waits for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Paired { device_id: String },
    Ended(PairEnd),
}

#[derive(Clone)]
struct Device {
    id: String,
    name: String,
    suite: Suite,
    public: Vec<u8>,
}

#[derive(Default)]
struct Inner {
    statics: HashMap<Suite, Zeroizing<Vec<u8>>>,
    devices: Vec<Device>,
    /// The supervisor has said which devices are paired.
    told: bool,
    pairing: Pairing,
}

/// The time now, Unix ms.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// What the bridge's connections share of pairing and the device list.
pub struct Pc {
    inner: Mutex<Inner>,
    /// Bumped at every change of the device list.
    devices: watch::Sender<u64>,
    events: mpsc::UnboundedSender<FromBridge>,
    outcomes: broadcast::Sender<(String, Outcome)>,
    /// The offer's next deadline changed.
    deadline: Notify,
    clock: fn() -> u64,
}

impl Pc {
    /// A PC with no keys and no devices yet; what it has to say goes to the returned receiver.
    pub fn new(clock: fn() -> u64) -> (Arc<Self>, mpsc::UnboundedReceiver<FromBridge>) {
        let (events, rx) = mpsc::unbounded_channel();
        let pc = Pc { inner: Mutex::default(), devices: watch::channel(0).0, events, outcomes: broadcast::channel(16).0, deadline: Notify::new(), clock };
        (Arc::new(pc), rx)
    }

    pub fn now(&self) -> u64 {
        (self.clock)()
    }

    /// One line to the supervisor.
    pub fn tell(&self, m: FromBridge) {
        let _ = self.events.send(m);
    }

    fn ended(&self, end: Option<(String, PairEnd)>) {
        if let Some((offer_id, reason)) = end {
            let _ = self.outcomes.send((offer_id.clone(), Outcome::Ended(reason)));
            self.tell(FromBridge::Ended { offer_id, reason });
        }
    }

    /// One message from the supervisor.
    pub fn control(&self, m: ToBridge) {
        let now = self.now();
        match m {
            ToBridge::Keys { x25519, p256 } => {
                let given = |s: Suite, k: &Option<SecretB64>| k.as_ref().and_then(|k| B64.decode(&k.0).ok()).map(Zeroizing::new).filter(|k| noise::private_ok(s, k));
                let (x, p) = (given(Suite::X25519, &x25519), given(Suite::P256, &p256));
                let (x, p, made) = match (x, p) {
                    (Some(x), Some(p)) => (x, p, false),
                    _ => match (noise::generate(Suite::X25519), noise::generate(Suite::P256)) {
                        (Ok(x), Ok(p)) => (x, p, true),
                        _ => return,
                    },
                };
                if made {
                    self.tell(FromBridge::KeysMade { x25519: SecretB64(B64.encode(&x[..])), p256: SecretB64(B64.encode(&p[..])) });
                }
                let end = {
                    let mut i = self.inner.lock().unwrap();
                    let changed = i.statics.get(&Suite::X25519).is_some_and(|old| old[..] != x[..]);
                    i.statics = HashMap::from([(Suite::X25519, x), (Suite::P256, p)]);
                    if changed { i.pairing.clear() } else { None }
                };
                self.ended(end);
            }
            ToBridge::Devices { devices } => {
                let list = devices.into_iter().filter_map(decode).collect();
                {
                    let mut i = self.inner.lock().unwrap();
                    (i.devices, i.told) = (list, true);
                }
                self.devices.send_modify(|g| *g += 1);
            }
            ToBridge::PairStart { offer_id } => {
                let r = self.inner.lock().unwrap().pairing.start(offer_id, now);
                if let Ok((view, replaced)) = r {
                    self.ended(replaced);
                    self.tell(FromBridge::Offer { offer_id: view.offer_id, secret: view.secret, code: view.code, expires_at: view.expires_at });
                }
                self.deadline.notify_one();
            }
            ToBridge::PairConfirm { offer_id, device } => {
                let r = self.inner.lock().unwrap().pairing.confirm(&offer_id, now);
                match r {
                    Ok(p) => {
                        let ok = decode(device.clone()).filter(|d| d.suite == p.suite && d.public == p.public);
                        match ok {
                            Some(d) => {
                                let device_id = d.id.clone();
                                self.inner.lock().unwrap().devices.push(d);
                                self.devices.send_modify(|g| *g += 1);
                                let _ = self.outcomes.send((offer_id.clone(), Outcome::Paired { device_id }));
                                self.tell(FromBridge::Ended { offer_id, reason: PairEnd::Paired });
                            }
                            None => self.ended(Some((offer_id, PairEnd::Failed))),
                        }
                    }
                    Err(end) => self.ended(end),
                }
                self.deadline.notify_one();
            }
            ToBridge::PairCancel { offer_id } => {
                let end = self.inner.lock().unwrap().pairing.end(&offer_id, PairEnd::Cancelled);
                self.ended(end);
                self.deadline.notify_one();
            }
            // The Tailscale check runs beside the listener (main.rs), not here.
            ToBridge::ServeCheck => {}
        }
    }

    /// Ends an offer whose time is up; when to look again.
    pub fn expire(&self) -> Option<u64> {
        let now = self.now();
        let (end, next) = {
            let mut i = self.inner.lock().unwrap();
            let end = i.pairing.expire(now);
            (end, i.pairing.next_deadline())
        };
        self.ended(end);
        next
    }

    /// Waits until the offer's deadline may have changed.
    pub async fn deadline_changed(&self) {
        self.deadline.notified().await
    }

    /// The PC's static private key for `suite`, once the supervisor gave it.
    pub fn static_key(&self, suite: Suite) -> Option<Zeroizing<Vec<u8>>> {
        self.inner.lock().unwrap().statics.get(&suite).cloned()
    }

    /// Whether the PC has its keys and its device list (no channel can be made before: a paired phone
    /// would be told it isn't).
    pub fn is_ready(&self) -> bool {
        let i = self.inner.lock().unwrap();
        !i.statics.is_empty() && i.told
    }

    /// A pairing handshake starts: its offer and PSK.
    pub fn begin_pair(&self, mode: Mode) -> Result<(String, Zeroizing<[u8; 32]>), Refused> {
        let r = self.inner.lock().unwrap().pairing.begin(mode, self.now());
        self.deadline.notify_one();
        r
    }

    /// A pairing handshake's last message was wrong: a try is taken.
    pub fn pair_failed(&self, offer_id: &str) {
        let end = self.inner.lock().unwrap().pairing.failed(offer_id);
        self.ended(end);
        self.deadline.notify_one();
    }

    /// A pairing handshake finished: the supervisor is told, and it waits for Pair.
    pub fn pair_finished(&self, offer_id: &str, sas: String, name: String, suite: Suite, public: Vec<u8>) -> Option<Pending> {
        let r = self.inner.lock().unwrap().pairing.finished(offer_id, self.now(), sas, name, suite, public);
        self.deadline.notify_one();
        match r {
            Ok(p) => {
                self.tell(FromBridge::Pending { offer_id: p.offer_id.clone(), sas: p.sas.clone(), name: p.name.clone(), suite: p.suite, public: B64.encode(&p.public), until: p.until });
                Some(p)
            }
            Err(end) => {
                self.ended(end);
                None
            }
        }
    }

    /// The phone waiting for Pair left.
    pub fn pair_left(&self, offer_id: &str) {
        let end = self.inner.lock().unwrap().pairing.end(offer_id, PairEnd::Left);
        self.ended(end);
        self.deadline.notify_one();
    }

    /// Pairings' outcomes, from now on.
    pub fn outcomes(&self) -> broadcast::Receiver<(String, Outcome)> {
        self.outcomes.subscribe()
    }

    /// The paired device with this static key, if any.
    pub fn device_for(&self, suite: Suite, public: &[u8]) -> Option<PhoneDevice> {
        let i = self.inner.lock().unwrap();
        i.devices.iter().find(|d| d.suite == suite && d.public == public).map(|d| PhoneDevice { id: d.id.clone(), name: d.name.clone() })
    }

    /// Whether device `id` is still paired.
    pub fn listed(&self, id: &str) -> bool {
        self.inner.lock().unwrap().devices.iter().any(|d| d.id == id)
    }

    /// Wakes at every change of the device list.
    pub fn revoked(&self) -> watch::Receiver<u64> {
        self.devices.subscribe()
    }

    /// Device `id` connected now.
    pub fn seen(&self, id: &str) {
        self.tell(FromBridge::Seen { device_id: id.to_owned(), at: self.now() });
    }
}

fn decode(d: BridgeDevice) -> Option<Device> {
    let public = B64.decode(&d.public).ok().filter(|k| k.len() == d.suite.public_len())?;
    Some(Device { id: d.id, name: d.name, suite: d.suite, public })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> u64 {
        1_764_000_000_000
    }

    fn drain(rx: &mut mpsc::UnboundedReceiver<FromBridge>) -> Vec<FromBridge> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn keys_are_made_when_none_are_given_and_kept_when_given() {
        let (pc, mut rx) = Pc::new(clock);
        pc.control(ToBridge::Keys { x25519: None, p256: None });
        let made = drain(&mut rx);
        let [FromBridge::KeysMade { x25519, p256 }] = &made[..] else { panic!("{made:?}") };
        let x = pc.static_key(Suite::X25519).unwrap();
        assert_eq!(B64.encode(&x[..]), x25519.0);
        let (pc2, mut rx2) = Pc::new(clock);
        pc2.control(ToBridge::Keys { x25519: Some(x25519.clone()), p256: Some(p256.clone()) });
        assert!(drain(&mut rx2).is_empty(), "given keys are not made again");
        assert_eq!(pc2.static_key(Suite::P256).unwrap()[..], pc.static_key(Suite::P256).unwrap()[..]);
        // A P-256 key out of range is no key: both are made new.
        pc2.control(ToBridge::Keys { x25519: Some(x25519.clone()), p256: Some(SecretB64(B64.encode([0xff; 32]))) });
        assert!(matches!(&drain(&mut rx2)[..], [FromBridge::KeysMade { .. }]));
    }

    /// Pair adds only the key the handshake proved: a confirm naming another key (or suite) adds
    /// nothing and ends the offer `failed`.
    #[test]
    fn pair_adds_only_the_key_the_handshake_proved() {
        for (suite, public) in [(Suite::X25519, [6u8; 32].to_vec()), (Suite::P256, [5u8; 32].to_vec())] {
            let (pc, mut rx) = Pc::new(clock);
            pc.control(ToBridge::Keys { x25519: None, p256: None });
            pc.control(ToBridge::PairStart { offer_id: "po-1".into() });
            drain(&mut rx);
            let (id, _) = pc.begin_pair(Mode::Code).unwrap();
            pc.pair_finished(&id, "123456".into(), "Phone".into(), Suite::X25519, vec![5; 32]).unwrap();
            drain(&mut rx);
            let device = BridgeDevice { id: "ph-1".into(), name: "Phone".into(), suite, public: B64.encode(&public) };
            pc.control(ToBridge::PairConfirm { offer_id: "po-1".into(), device });
            assert_eq!(drain(&mut rx), [FromBridge::Ended { offer_id: "po-1".into(), reason: PairEnd::Failed }], "{suite:?}");
            assert!(!pc.listed("ph-1"), "{suite:?}: another key was paired");
        }
        // The key it proved: paired.
        let (pc, mut rx) = Pc::new(clock);
        pc.control(ToBridge::Keys { x25519: None, p256: None });
        pc.control(ToBridge::PairStart { offer_id: "po-1".into() });
        let (id, _) = pc.begin_pair(Mode::Code).unwrap();
        pc.pair_finished(&id, "123456".into(), "Phone".into(), Suite::X25519, vec![5; 32]).unwrap();
        drain(&mut rx);
        pc.control(ToBridge::PairConfirm { offer_id: "po-1".into(), device: BridgeDevice { id: "ph-1".into(), name: "Phone".into(), suite: Suite::X25519, public: B64.encode([5u8; 32]) } });
        assert_eq!(drain(&mut rx), [FromBridge::Ended { offer_id: "po-1".into(), reason: PairEnd::Paired }]);
        assert!(pc.listed("ph-1"));
    }

    #[test]
    fn the_device_list_is_the_grant_and_a_change_wakes_connections() {
        let (pc, _rx) = Pc::new(clock);
        let mut woke = pc.revoked();
        let d = BridgeDevice { id: "ph-1".into(), name: "Phone".into(), suite: Suite::X25519, public: B64.encode([5; 32]) };
        pc.control(ToBridge::Devices { devices: vec![d.clone(), BridgeDevice { public: "not base64!".into(), ..d.clone() }] });
        assert!(woke.has_changed().unwrap());
        woke.borrow_and_update();
        assert_eq!(pc.device_for(Suite::X25519, &[5; 32]).map(|d| d.id), Some("ph-1".into()));
        assert_eq!(pc.device_for(Suite::P256, &[5; 32]), None, "another suite");
        assert_eq!(pc.device_for(Suite::X25519, &[6; 32]), None);
        pc.control(ToBridge::Devices { devices: vec![] });
        assert!(woke.has_changed().unwrap());
        assert!(!pc.listed("ph-1"));
    }
}
