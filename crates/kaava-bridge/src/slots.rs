//! Which connections may stay: a phone that proved itself and spoke has one of [`MAX_PHONES`] places,
//! one a device (its new connection ends its old one, which may be long dead); one that has not yet
//! waits apart, so nobody else on the tailnet can hold a paired phone's place. The oldest of too many
//! waiting makes room: a real handshake is over in a moment.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use tokio::sync::oneshot;

/// At most this many paired phones at once.
pub const MAX_PHONES: usize = 4;
/// At most this many connections that have proved nothing yet.
pub const MAX_WAITING: usize = 16;

/// Why a connection has to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kick {
    /// The same device connected again.
    Replaced,
    /// Too many were waiting.
    Crowded,
}

struct Place {
    id: u64,
    device: Option<String>,
    kick: oneshot::Sender<Kick>,
}

#[derive(Default)]
struct Inner {
    last: u64,
    waiting: VecDeque<Place>,
    live: Vec<Place>,
}

#[derive(Default)]
pub struct Slots(Mutex<Inner>);

/// One connection's place, until it is dropped.
pub struct Slot {
    slots: Arc<Slots>,
    id: u64,
    /// Told when the connection has to go.
    pub kicked: oneshot::Receiver<Kick>,
}

impl Slots {
    /// A new connection, waiting.
    pub fn enter(self: &Arc<Self>) -> Slot {
        let (kick, kicked) = oneshot::channel();
        let mut i = self.0.lock().unwrap();
        i.last += 1;
        let id = i.last;
        i.waiting.push_back(Place { id, device: None, kick });
        if i.waiting.len() > MAX_WAITING
            && let Some(oldest) = i.waiting.pop_front()
        {
            let _ = oldest.kick.send(Kick::Crowded);
        }
        Slot { slots: Arc::clone(self), id, kicked }
    }
}

impl Slot {
    /// The phone proved it is `device` and spoke: its place among the phones, its older connection told
    /// to go. `false`: there is none (or it has just been told to go itself).
    pub fn live(&self, device: Option<&str>) -> bool {
        let mut i = self.slots.0.lock().unwrap();
        let Some(at) = i.waiting.iter().position(|p| p.id == self.id) else { return false };
        if let Some(d) = device
            && let Some(old) = i.live.iter().position(|p| p.device.as_deref() == Some(d))
        {
            let _ = i.live.remove(old).kick.send(Kick::Replaced);
        }
        if i.live.len() >= MAX_PHONES {
            return false;
        }
        let mut p = i.waiting.remove(at).expect("found above");
        p.device = device.map(str::to_owned);
        i.live.push(p);
        true
    }

    /// The phone proved it has the code and waits for Pair, minutes perhaps (one can at a time): it is
    /// no longer one of those that make room.
    pub fn pairing(&self) -> bool {
        let mut i = self.slots.0.lock().unwrap();
        let n = i.waiting.len();
        i.waiting.retain(|p| p.id != self.id);
        i.waiting.len() < n
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut i = self.slots.0.lock().unwrap();
        i.waiting.retain(|p| p.id != self.id);
        i.live.retain(|p| p.id != self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_has_one_place_and_its_new_connection_takes_it() {
        let s = Arc::new(Slots::default());
        let mut dead: Vec<Slot> = (0..MAX_PHONES).map(|n| s.enter_live(&format!("ph-{n}"))).collect();
        let other = s.enter();
        assert!(!other.live(Some("ph-9")), "a fifth phone");
        let back = s.enter_live("ph-1");
        assert_eq!(dead[1].kicked.try_recv(), Ok(Kick::Replaced));
        assert!(dead[0].kicked.try_recv().is_err(), "another device was told to go");
        // The old one's end does not take the new one's place away.
        drop(dead.remove(1));
        assert!(!s.enter().live(Some("ph-9")));
        drop(back);
        assert!(s.enter().live(Some("ph-9")));
    }

    #[test]
    fn those_that_prove_nothing_hold_no_phones_place_and_the_oldest_makes_room() {
        let s = Arc::new(Slots::default());
        let mut pairing = s.enter();
        assert!(pairing.pairing());
        let mut idle: Vec<Slot> = (0..MAX_WAITING).map(|_| s.enter()).collect();
        assert!(idle[0].kicked.try_recv().is_err(), "the last that fits");
        let phone = s.enter();
        assert_eq!(idle[0].kicked.try_recv(), Ok(Kick::Crowded));
        assert!(idle[1].kicked.try_recv().is_err());
        assert!(phone.live(Some("ph-1")));
        assert!(!idle[0].live(Some("ph-2")), "told to go, then let in");
        assert!(pairing.kicked.try_recv().is_err(), "a phone waiting for Pair was sent away");
    }

    impl Slots {
        fn enter_live(self: &Arc<Self>, device: &str) -> Slot {
            let x = self.enter();
            assert!(x.live(Some(device)));
            x
        }
    }
}
