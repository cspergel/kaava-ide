//! Pairing offers (the plan's §2.2, CP5): one at a time, each a 16-byte secret for the QR and a
//! 10-character code to type, good for [`PAIR_CODE_MS`] to start a handshake, [`PAIR_TRIES`]
//! handshakes, and one use. Pure: each call is given the time, so the tests drive the clock.
//!
//! An offer's life:
//! - **Open** from [`Pairing::start`] until it expires, its tries run out, or a handshake starts.
//! - **A handshake started** ([`Pairing::begin`]): a try is taken whatever happens next; while it
//!   runs no other may start (each is refused, and counted). If it fails ([`Pairing::failed`]) the
//!   offer is open again, if a try and time are left. If it finishes ([`Pairing::finished`]) the
//!   offer is **pending**: no handshake can use it again.
//! - **Pending** until Pair ([`Pairing::confirm`]) or Cancel on the PC, the phone leaving, or
//!   [`PAIR_CONFIRM_MS`] passing ([`Pairing::expire`]). Then it is gone: no code is ever good twice.

use anyhow::Result;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use kaava_ipc::{
    PairEnd, SecretB64, Suite,
    phone_pair::{CODE_ALPHABET, PAIR_CODE_LEN, PAIR_CODE_MS, PAIR_CONFIRM_MS, PAIR_SECRET_LEN, PAIR_TRIES},
};
use zeroize::Zeroizing;

use crate::noise::{Mode, psk};

/// What a finished handshake left, waiting for Pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub offer_id: String,
    pub sas: String,
    pub name: String,
    pub suite: Suite,
    pub public: Vec<u8>,
    pub until: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Open,
    /// A handshake is running (it took a try).
    Trying,
    Pending(Pending),
}

struct Offer {
    id: String,
    secret: Zeroizing<[u8; PAIR_SECRET_LEN]>,
    code: Zeroizing<String>,
    expires_at: u64,
    tries: u32,
    state: State,
}

/// The offer as the PC shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferView {
    pub offer_id: String,
    pub secret: SecretB64,
    pub code: SecretB64,
    pub expires_at: u64,
}

/// Why a handshake may not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No offer (none made, or it ended).
    None,
    /// Another handshake is running.
    Busy,
    /// Already used: pending, waiting for Pair.
    Used,
}

/// The one pairing offer, if any.
#[derive(Default)]
pub struct Pairing {
    offer: Option<Offer>,
}

impl Pairing {
    /// A new offer with fresh random secrets. An earlier one ends `replaced` (returned).
    pub fn start(&mut self, offer_id: String, now: u64) -> Result<(OfferView, Option<(String, PairEnd)>)> {
        let mut secret = Zeroizing::new([0u8; PAIR_SECRET_LEN]);
        getrandom::fill(&mut secret[..]).map_err(|e| anyhow::anyhow!("random numbers: {e}"))?;
        let mut raw = Zeroizing::new([0u8; PAIR_CODE_LEN]);
        getrandom::fill(&mut raw[..]).map_err(|e| anyhow::anyhow!("random numbers: {e}"))?;
        // 10 characters of 5 bits each: a byte's low 5 bits are uniform over the 32 letters.
        let code = Zeroizing::new(raw.iter().map(|b| CODE_ALPHABET[(b & 31) as usize] as char).collect::<String>());
        Ok(self.start_with(offer_id, now, secret, code))
    }

    /// [`Self::start`] with given secrets (the tests).
    pub fn start_with(&mut self, offer_id: String, now: u64, secret: Zeroizing<[u8; PAIR_SECRET_LEN]>, code: Zeroizing<String>) -> (OfferView, Option<(String, PairEnd)>) {
        let replaced = self.offer.take().map(|o| (o.id, PairEnd::Replaced));
        let view = OfferView { offer_id: offer_id.clone(), secret: SecretB64(B64.encode(&secret[..])), code: SecretB64(code.to_string()), expires_at: now + PAIR_CODE_MS };
        self.offer = Some(Offer { id: offer_id, secret, code, expires_at: now + PAIR_CODE_MS, tries: PAIR_TRIES, state: State::Open });
        (view, replaced)
    }

    /// The offer's id, if one is live.
    pub fn offer_id(&self) -> Option<&str> {
        self.offer.as_ref().map(|o| o.id.as_str())
    }

    /// A phone's handshake starts with `mode`: the PSK for it, and the try is taken. Refused (and
    /// the try still counted, if an offer is open) while another runs; refused once used.
    pub fn begin(&mut self, mode: Mode, now: u64) -> Result<(String, Zeroizing<[u8; 32]>), Refused> {
        self.expire(now);
        let Some(o) = self.offer.as_mut() else { return Err(Refused::None) };
        match o.state {
            State::Pending(_) => return Err(Refused::Used),
            State::Trying => {
                o.tries = o.tries.saturating_sub(1);
                return Err(Refused::Busy);
            }
            State::Open => {}
        }
        o.tries -= 1;
        o.state = State::Trying;
        let key = match mode {
            Mode::Qr => psk(&o.secret[..], Mode::Qr),
            Mode::Code => psk(o.code.as_bytes(), Mode::Code),
        };
        Ok((o.id.clone(), key))
    }

    /// The running handshake failed (a wrong code, a dropped connection, a changed byte). The
    /// offer is open again if it has a try left, else void (`tries`).
    pub fn failed(&mut self, offer_id: &str) -> Option<(String, PairEnd)> {
        let o = self.offer.as_mut().filter(|o| o.id == offer_id && o.state == State::Trying)?;
        if o.tries == 0 {
            return self.offer.take().map(|o| (o.id, PairEnd::Tries));
        }
        o.state = State::Open;
        None
    }

    /// The running handshake finished: the offer is pending until Pair. `Err` if it expired
    /// meanwhile (ended, returned): the phone is told so.
    pub fn finished(&mut self, offer_id: &str, now: u64, sas: String, name: String, suite: Suite, public: Vec<u8>) -> Result<Pending, Option<(String, PairEnd)>> {
        let Some(o) = self.offer.as_mut().filter(|o| o.id == offer_id && o.state == State::Trying) else { return Err(None) };
        if now >= o.expires_at {
            return Err(self.offer.take().map(|o| (o.id, PairEnd::Expired)));
        }
        let p = Pending { offer_id: offer_id.to_owned(), sas, name, suite, public, until: now + PAIR_CONFIRM_MS };
        o.state = State::Pending(p.clone());
        Ok(p)
    }

    /// Pair, on the PC: the pending handshake, and the offer is gone. `Err` with the end if it
    /// is no longer pending (it expired, or no such offer).
    pub fn confirm(&mut self, offer_id: &str, now: u64) -> Result<Pending, Option<(String, PairEnd)>> {
        if let Some(end) = self.expire(now) {
            return Err(Some(end));
        }
        match self.offer.as_ref() {
            Some(Offer { id, state: State::Pending(_), .. }) if id == offer_id => {}
            _ => return Err(None),
        }
        match self.offer.take().map(|o| o.state) {
            Some(State::Pending(p)) => Ok(p),
            _ => unreachable!("checked above"),
        }
    }

    /// Cancel on the PC, or the phone left (`reason`): the offer ends, if it is `offer_id`.
    pub fn end(&mut self, offer_id: &str, reason: PairEnd) -> Option<(String, PairEnd)> {
        self.offer.as_ref().filter(|o| o.id == offer_id)?;
        self.offer.take().map(|o| (o.id, reason))
    }

    /// Ends the offer if its time is up at `now`: a code past its 2 minutes with no handshake
    /// finished, or a pending one past its wait. A handshake that is running is left to finish
    /// (it is checked at [`Self::finished`]).
    pub fn expire(&mut self, now: u64) -> Option<(String, PairEnd)> {
        let o = self.offer.as_ref()?;
        let over = match &o.state {
            State::Open => now >= o.expires_at,
            State::Trying => false,
            State::Pending(p) => now >= p.until,
        };
        if over { self.offer.take().map(|o| (o.id, PairEnd::Expired)) } else { None }
    }

    /// When [`Self::expire`] next has something to do, if ever.
    pub fn next_deadline(&self) -> Option<u64> {
        let o = self.offer.as_ref()?;
        match &o.state {
            State::Open => Some(o.expires_at),
            State::Trying => None,
            State::Pending(p) => Some(p.until),
        }
    }

    /// Ends every offer (new PC keys: Unpair all).
    pub fn clear(&mut self) -> Option<(String, PairEnd)> {
        self.offer.take().map(|o| (o.id, PairEnd::Replaced))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_764_000_000_000;

    fn offer(p: &mut Pairing) -> OfferView {
        p.start_with("po-1".into(), T0, Zeroizing::new([7; PAIR_SECRET_LEN]), Zeroizing::new("ABCDEFGHJK".into())).0
    }

    fn finish(p: &mut Pairing, now: u64) -> Result<Pending, Option<(String, PairEnd)>> {
        p.finished("po-1", now, "123456".into(), "Phone".into(), Suite::X25519, vec![1; 32])
    }

    #[test]
    fn a_code_works_once() {
        let mut p = Pairing::default();
        let v = offer(&mut p);
        assert_eq!((v.code.0.as_str(), v.expires_at), ("ABCDEFGHJK", T0 + PAIR_CODE_MS));
        let (_, key) = p.begin(Mode::Code, T0).unwrap();
        assert_eq!(*key, *psk(b"ABCDEFGHJK", Mode::Code));
        finish(&mut p, T0 + 1).unwrap();
        assert_eq!(p.begin(Mode::Code, T0 + 2).err(), Some(Refused::Used), "pending: no second handshake");
        assert_eq!(p.confirm("po-1", T0 + 3).unwrap().sas, "123456");
        assert_eq!(p.begin(Mode::Code, T0 + 4).err(), Some(Refused::None), "used: gone");
        assert_eq!(p.confirm("po-1", T0 + 5), Err(None), "Pair twice");
    }

    #[test]
    fn five_tries_then_the_code_is_void() {
        let mut p = Pairing::default();
        offer(&mut p);
        for n in 1..PAIR_TRIES {
            p.begin(Mode::Qr, T0).unwrap();
            assert_eq!(p.failed("po-1"), None, "try {n} left the code open");
        }
        p.begin(Mode::Qr, T0).unwrap();
        assert_eq!(p.failed("po-1"), Some(("po-1".into(), PairEnd::Tries)), "the 5th failure voids it");
        assert_eq!(p.begin(Mode::Qr, T0).err(), Some(Refused::None));
    }

    #[test]
    fn a_handshake_started_while_another_runs_is_refused_and_counted() {
        let mut p = Pairing::default();
        offer(&mut p);
        p.begin(Mode::Qr, T0).unwrap();
        for _ in 0..PAIR_TRIES - 1 {
            assert_eq!(p.begin(Mode::Qr, T0).err(), Some(Refused::Busy));
        }
        assert_eq!(p.failed("po-1"), Some(("po-1".into(), PairEnd::Tries)), "the busy refusals took the tries");
    }

    #[test]
    fn two_minutes_then_the_code_is_void_at_the_boundary() {
        let mut p = Pairing::default();
        offer(&mut p);
        let end = T0 + PAIR_CODE_MS;
        assert!(p.begin(Mode::Code, end - 1).is_ok(), "1 ms before: taken");
        assert_eq!(p.failed("po-1"), None);
        assert_eq!(p.begin(Mode::Code, end).err(), Some(Refused::None), "at 2:00: void");
        // A handshake started in time but finished late is refused too.
        offer(&mut p);
        p.begin(Mode::Code, end - 1).unwrap();
        assert_eq!(finish(&mut p, end), Err(Some(("po-1".into(), PairEnd::Expired))));
        assert_eq!(p.offer_id(), None);
    }

    #[test]
    fn pending_waits_its_own_two_minutes_for_pair() {
        let mut p = Pairing::default();
        offer(&mut p);
        p.begin(Mode::Code, T0).unwrap();
        let pending = finish(&mut p, T0 + 1_000).unwrap();
        assert_eq!(pending.until, T0 + 1_000 + PAIR_CONFIRM_MS);
        assert_eq!(p.next_deadline(), Some(pending.until));
        assert_eq!(p.confirm("po-1", pending.until), Err(Some(("po-1".into(), PairEnd::Expired))));
        offer(&mut p);
        p.begin(Mode::Code, T0).unwrap();
        let pending = finish(&mut p, T0 + 1_000).unwrap();
        assert!(p.confirm("po-1", pending.until - 1).is_ok(), "1 ms before: taken");
    }

    #[test]
    fn a_new_offer_replaces_the_old_and_cancel_ends_it() {
        let mut p = Pairing::default();
        offer(&mut p);
        let (_, replaced) = p.start_with("po-2".into(), T0, Zeroizing::new([8; PAIR_SECRET_LEN]), Zeroizing::new("ZZZZZZZZZZ".into()));
        assert_eq!(replaced, Some(("po-1".into(), PairEnd::Replaced)));
        assert_eq!(p.end("po-1", PairEnd::Cancelled), None, "an old id ends nothing");
        assert_eq!(p.end("po-2", PairEnd::Cancelled), Some(("po-2".into(), PairEnd::Cancelled)));
        assert_eq!(p.begin(Mode::Qr, T0).err(), Some(Refused::None));
    }

    #[test]
    fn real_offers_are_random_and_of_their_alphabet() {
        let mut p = Pairing::default();
        let a = p.start("a".into(), T0).unwrap().0;
        let b = p.start("b".into(), T0).unwrap().0;
        assert_ne!(a.secret, b.secret);
        assert_ne!(a.code, b.code);
        for v in [a, b] {
            assert_eq!(B64.decode(&v.secret.0).unwrap().len(), PAIR_SECRET_LEN);
            assert_eq!(kaava_ipc::phone_pair::normalize_code(&v.code.0).as_deref(), Some(v.code.0.as_str()));
        }
    }
}
