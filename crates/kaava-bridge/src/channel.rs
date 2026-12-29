//! The phone's channel, behind a trait (the plan's §2.3; Task 6).
//!
//! The bridge carries WebSocket binary frames between the phone and itself. A [`Channel`] turns
//! them into the phone's JSON and back. The real one is [`Noise`] (`noise.rs`): its first frame
//! says whether the phone is pairing (`Noise_XXpsk3`) or connecting (`Noise_IK`), every frame
//! after the handshake must open under the next nonce, and any failure closes the connection.
//!
//! - **Pairing** proves the phone has the offer's code (its PSK; a wrong one takes one of the offer's
//!   tries), and ends in [`Opened::PairPending`]: the phone waits for Pair on the PC, and nothing else goes
//!   over that channel ([`Channel::ready`] stays false, so no action can pass).
//! - **Connecting** proves the phone holds the static key of a paired device: any other is
//!   refused at its first message. IK's first message can be replayed, so it must carry nothing:
//!   a payload in it closes the connection, and only frames under the session's own keys are
//!   acted on. A device that leaves the list (Revoke) fails its very next frame either way.
//!
//! **The test-only plaintext channel** ([`Plaintext`]) exists only with the `test-plaintext`
//! feature *and* debug assertions, so no release build has it, and a release build started with
//! `--channel plaintext-test` refuses to run ([`by_name`]; `tests/release_refuses_plaintext.rs`).

use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use kaava_ipc::{PhoneDevice, Suite};
use serde::Deserialize;
use snow::HandshakeState;
use tokio::sync::broadcast;

use crate::{
    devices::{Outcome, Pc},
    noise::{self, Header, Kind, Transport},
};

/// What a frame from the phone turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub enum Opened {
    /// A handshake message, or a part of a longer message: nothing to act on. `reply`, if any,
    /// goes back to the phone as it is.
    Handshake { reply: Option<Vec<u8>> },
    /// One of the phone's JSON messages.
    Message(String),
    /// A pairing handshake finished for offer `offer_id`: the phone waits for Pair on the PC until
    /// `until` (Unix ms).
    PairPending { offer_id: String, until: u64 },
}

/// The WebSocket close codes the phone acts on (`apps/phone/src/channel/link.ts`): it is not paired with
/// this PC any more, and it is connected elsewhere (its own newer connection).
pub const NOT_PAIRED: u16 = 4403;
pub const REPLACED: u16 = 4409;

/// One phone connection's channel. Any `Err` closes the connection.
pub trait Channel: Send {
    /// A frame from the phone.
    fn open(&mut self, frame: &[u8]) -> Result<Opened>;
    /// A message to the phone, as its frames.
    fn seal(&mut self, text: &str) -> Result<Vec<Vec<u8>>>;
    /// The handshake is complete and proved a paired device: only then may anything be acted on
    /// (the plan's §2.3: IK's first message can be replayed, so it carries no action).
    fn ready(&self) -> bool;
    /// The paired device on the other end, from the bridge's own device list once the handshake
    /// proved it, never from the phone's words. A start from the phone needs one
    /// (phone_start.rs): `None` refuses it.
    fn device(&self) -> Option<PhoneDevice> {
        None
    }
    /// A pairing channel's outcomes (Pair or not, for any offer), from the channel's start.
    fn outcomes(&mut self) -> Option<broadcast::Receiver<(String, Outcome)>> {
        None
    }
    /// The phone tried to connect as a device this PC doesn't have: it is told so ([`NOT_PAIRED`]), and
    /// nothing else may make it forget its pairing.
    fn unknown(&self) -> bool {
        false
    }
    /// The device list changed: `false` if this channel's device is no longer in it (the
    /// connection closes at once).
    fn still_paired(&self) -> bool {
        true
    }
}

/// Makes each connection's channel.
pub trait ChannelKind: Send + Sync {
    /// A new connection's channel, or why none can be made (the connection is refused).
    fn start(&self) -> Result<Box<dyn Channel>>;
    fn name(&self) -> &'static str;
    /// The PC's pairing state, for a channel that has one.
    fn pc(&self) -> Option<&Arc<Pc>> {
        None
    }
}

/// The encrypted channel (the plan's CP4).
pub struct Noise(pub Arc<Pc>);

impl ChannelKind for Noise {
    fn start(&self) -> Result<Box<dyn Channel>> {
        ensure!(self.0.is_ready(), "pairing isn't available yet: the PC's keys and devices have not arrived");
        Ok(Box::new(NoiseChannel { pc: Arc::clone(&self.0), outcomes: Some(self.0.outcomes()), state: State::Start, unknown: false }))
    }

    fn name(&self) -> &'static str {
        "noise"
    }

    fn pc(&self) -> Option<&Arc<Pc>> {
        Some(&self.0)
    }
}

/// What a pairing phone says in its third message: the name it suggests.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairHello {
    name: String,
}

enum State {
    Start,
    /// A pairing handshake after its second message.
    Pairing { hs: Box<HandshakeState>, offer_id: String, suite: Suite },
    /// Pairing done, waiting for Pair: no message is taken from the phone.
    Pending { offer_id: String, t: Transport },
    /// A paired device's connection.
    Connected { t: Transport, device: PhoneDevice },
    /// Failed: nothing more opens or seals.
    Dead,
}

struct NoiseChannel {
    pc: Arc<Pc>,
    outcomes: Option<broadcast::Receiver<(String, Outcome)>>,
    state: State,
    unknown: bool,
}

impl NoiseChannel {
    fn first(&mut self, frame: &[u8]) -> Result<Opened> {
        let (header, m1) = Header::parse(frame)?;
        let private = self.pc.static_key(header.suite).ok_or_else(|| anyhow!("no PC key"))?;
        match header.kind {
            Kind::Pair => {
                let mode = header.mode.expect("a pairing header has a mode");
                let (offer_id, psk) = self.pc.begin_pair(mode).map_err(|r| anyhow!("no pairing: {r:?}"))?;
                let step = || -> Result<(HandshakeState, Vec<u8>)> {
                    let mut hs = noise::responder(&header, &private, Some(&psk))?;
                    ensure!(noise::read(&mut hs, m1)?.is_empty(), "a payload in the first pairing message");
                    let m2 = noise::write(&mut hs, &[])?;
                    Ok((hs, m2))
                };
                let (hs, m2) = step()?;
                self.state = State::Pairing { hs: Box::new(hs), offer_id, suite: header.suite };
                Ok(Opened::Handshake { reply: Some(m2) })
            }
            Kind::Connect => {
                let mut hs = noise::responder(&header, &private, None)?;
                // IK's first message can be replayed: it carries nothing, and nothing in it is acted on.
                // It opens only under the key this phone paired with: after Unpair all the PC has another.
                let payload = noise::read(&mut hs, m1).inspect_err(|_| self.unknown = true)?;
                ensure!(payload.is_empty(), "a payload in IK's first message");
                let public = hs.get_remote_static().ok_or_else(|| anyhow!("no static key"))?.to_vec();
                let device = self.pc.device_for(header.suite, &public);
                self.unknown = device.is_none();
                let device = device.ok_or_else(|| anyhow!("not a paired device"))?;
                let m2 = noise::write(&mut hs, &[])?;
                let t = Transport::new(hs)?;
                self.pc.seen(&device.id);
                self.state = State::Connected { t, device };
                Ok(Opened::Handshake { reply: Some(m2) })
            }
        }
    }
}

impl Channel for NoiseChannel {
    fn open(&mut self, frame: &[u8]) -> Result<Opened> {
        let state = std::mem::replace(&mut self.state, State::Dead);
        match state {
            State::Start => self.first(frame),
            State::Pairing { mut hs, offer_id, suite } => {
                let step = |hs: &mut HandshakeState| -> Result<(String, Vec<u8>, String)> {
                    let payload = noise::read(hs, frame)?;
                    let hello: PairHello = serde_json::from_slice(&payload)?;
                    let public = hs.get_remote_static().ok_or_else(|| anyhow!("no static key"))?.to_vec();
                    Ok((noise::sas(hs.get_handshake_hash()), public, kaava_ipc::phone_pair::clean_name(&hello.name)))
                };
                let (sas, public, name) = match step(&mut hs) {
                    Ok(v) => v,
                    Err(e) => {
                        self.pc.pair_failed(&offer_id);
                        return Err(e);
                    }
                };
                let t = Transport::new(*hs)?;
                let p = self.pc.pair_finished(&offer_id, sas, name, suite, public).ok_or_else(|| anyhow!("the code expired"))?;
                self.state = State::Pending { offer_id: p.offer_id.clone(), t };
                Ok(Opened::PairPending { offer_id: p.offer_id, until: p.until })
            }
            State::Pending { offer_id, .. } => {
                self.pc.pair_left(&offer_id);
                bail!("a pairing phone sends nothing while it waits")
            }
            State::Connected { mut t, device } => {
                ensure!(self.pc.listed(&device.id), "revoked");
                let opened = t.open(frame)?;
                self.state = State::Connected { t, device };
                match opened {
                    Some(m) => Ok(Opened::Message(String::from_utf8(m)?)),
                    None => Ok(Opened::Handshake { reply: None }),
                }
            }
            State::Dead => bail!("the channel failed"),
        }
    }

    fn seal(&mut self, text: &str) -> Result<Vec<Vec<u8>>> {
        match &mut self.state {
            State::Connected { t, device } => {
                if !self.pc.listed(&device.id) {
                    self.state = State::Dead;
                    bail!("revoked");
                }
                t.seal(text.as_bytes())
            }
            // Only the bridge's own pairing messages, which phone.rs alone sends.
            State::Pending { t, .. } => t.seal(text.as_bytes()),
            _ => bail!("no channel yet"),
        }
    }

    fn ready(&self) -> bool {
        matches!(self.state, State::Connected { .. })
    }

    fn device(&self) -> Option<PhoneDevice> {
        match &self.state {
            State::Connected { device, .. } => Some(device.clone()),
            _ => None,
        }
    }

    fn outcomes(&mut self) -> Option<broadcast::Receiver<(String, Outcome)>> {
        self.outcomes.take()
    }

    fn unknown(&self) -> bool {
        self.unknown
    }

    fn still_paired(&self) -> bool {
        match &self.state {
            State::Connected { device, .. } => self.pc.listed(&device.id),
            _ => true,
        }
    }
}

impl Drop for NoiseChannel {
    /// A phone that goes while it waits for Pair ends the offer (`left`).
    fn drop(&mut self) {
        if let State::Pending { offer_id, .. } = &self.state {
            self.pc.pair_left(offer_id);
        }
    }
}

/// Whether this build has the plaintext test channel.
pub const PLAINTEXT_BUILT: bool = cfg!(all(feature = "test-plaintext", debug_assertions));

/// The channel named on the command line (`--channel`): `noise` (the default), or
/// `plaintext-test` in a test build only. A release build refuses plaintext whatever its features.
pub fn by_name(name: &str, pc: Arc<Pc>) -> Result<Box<dyn ChannelKind>> {
    match name {
        "noise" => Ok(Box::new(Noise(pc))),
        "plaintext-test" => plaintext(),
        other => bail!("unknown channel {other:?}"),
    }
}

#[cfg(all(feature = "test-plaintext", debug_assertions))]
fn plaintext() -> Result<Box<dyn ChannelKind>> {
    Ok(Box::new(Plaintext))
}

#[cfg(not(all(feature = "test-plaintext", debug_assertions)))]
fn plaintext() -> Result<Box<dyn ChannelKind>> {
    bail!("the plaintext channel is for tests only: this build refuses it")
}

/// TEST ONLY: frames are the JSON as UTF-8, no handshake, no encryption. Never in a release
/// build (see the module docs).
#[cfg(all(feature = "test-plaintext", debug_assertions))]
pub struct Plaintext;

#[cfg(all(feature = "test-plaintext", debug_assertions))]
impl ChannelKind for Plaintext {
    fn start(&self) -> Result<Box<dyn Channel>> {
        Ok(Box::new(PlaintextChannel))
    }

    fn name(&self) -> &'static str {
        "plaintext-test"
    }
}

#[cfg(all(feature = "test-plaintext", debug_assertions))]
struct PlaintextChannel;

#[cfg(all(feature = "test-plaintext", debug_assertions))]
impl Channel for PlaintextChannel {
    fn open(&mut self, frame: &[u8]) -> Result<Opened> {
        Ok(Opened::Message(String::from_utf8(frame.to_vec())?))
    }

    fn seal(&mut self, text: &str) -> Result<Vec<Vec<u8>>> {
        Ok(vec![text.as_bytes().to_vec()])
    }

    fn ready(&self) -> bool {
        true
    }

    /// The test channel's one device.
    fn device(&self) -> Option<PhoneDevice> {
        Some(PhoneDevice { id: TEST_DEVICE_ID.into(), name: TEST_DEVICE_NAME.into() })
    }
}

/// TEST ONLY: the plaintext channel's device.
#[cfg(all(feature = "test-plaintext", debug_assertions))]
pub const TEST_DEVICE_ID: &str = "plaintext-test";
#[cfg(all(feature = "test-plaintext", debug_assertions))]
pub const TEST_DEVICE_NAME: &str = "Test phone";

#[cfg(test)]
mod tests {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
    use kaava_ipc::{BridgeDevice, FromBridge, PairEnd, ToBridge};

    use super::*;
    use crate::noise::Mode;

    fn clock() -> u64 {
        1_764_000_000_000
    }

    fn pc() -> (Arc<Pc>, tokio::sync::mpsc::UnboundedReceiver<FromBridge>) {
        let (pc, mut rx) = Pc::new(clock);
        pc.control(ToBridge::Keys { x25519: None, p256: None });
        pc.control(ToBridge::Devices { devices: vec![] });
        while rx.try_recv().is_ok() {}
        (pc, rx)
    }

    /// A phone's IK first message for `phone` (its private key) to this PC.
    fn ik(pc: &Pc, suite: Suite, phone: &[u8], payload: &[u8]) -> (HandshakeState, Vec<u8>) {
        let header = Header { kind: Kind::Connect, suite, mode: None };
        let pc_public = noise::public(suite, &pc.static_key(suite).unwrap()).unwrap();
        let mut hs = noise::initiator(&header, phone, Some(&pc_public), None, None).unwrap();
        let m1 = noise::write(&mut hs, payload).unwrap();
        (hs, [&header.bytes()[..], &m1].concat())
    }

    fn paired(pc: &Pc, suite: Suite) -> Vec<u8> {
        let phone = noise::generate(suite).unwrap();
        let public = noise::public(suite, &phone).unwrap();
        pc.control(ToBridge::Devices { devices: vec![BridgeDevice { id: "ph-1".into(), name: "Phone".into(), suite, public: B64.encode(public) }] });
        phone.to_vec()
    }

    #[test]
    fn no_keys_no_channel_and_plaintext_only_in_a_test_build() {
        let (pc, _rx) = Pc::new(clock);
        assert!(by_name("noise", Arc::clone(&pc)).unwrap().start().is_err(), "before the supervisor sends keys");
        assert!(by_name("plain", Arc::clone(&pc)).is_err());
        assert_eq!(PLAINTEXT_BUILT, cfg!(debug_assertions));
        assert_eq!(by_name("plaintext-test", pc).is_ok(), PLAINTEXT_BUILT);
    }

    #[test]
    fn a_paired_device_connects_in_both_suites_and_an_unpaired_one_is_refused() {
        for suite in Suite::ALL {
            let (pc, mut rx) = pc();
            let phone = paired(&pc, suite);
            let kind = Noise(Arc::clone(&pc));
            let mut ch = kind.start().unwrap();
            let (mut hs, f1) = ik(&pc, suite, &phone, &[]);
            let Opened::Handshake { reply: Some(m2) } = ch.open(&f1).unwrap() else { panic!() };
            assert!(ch.ready());
            assert_eq!(ch.device().unwrap().id, "ph-1");
            assert!(matches!(rx.try_recv(), Ok(FromBridge::Seen { device_id, .. }) if device_id == "ph-1"));
            noise::read(&mut hs, &m2).unwrap();
            let mut t = Transport::new(hs).unwrap();
            assert_eq!(ch.open(&t.seal(br#"{"type":"ping"}"#).unwrap()[0]).unwrap(), Opened::Message(r#"{"type":"ping"}"#.into()));
            let back = ch.seal("pong").unwrap();
            assert_eq!(t.open(&back[0]).unwrap().unwrap(), b"pong");
            // Another key, never paired.
            let mut ch = kind.start().unwrap();
            let (_, f1) = ik(&pc, suite, &noise::generate(suite).unwrap(), &[]);
            assert!(ch.open(&f1).is_err());
            assert!(!ch.ready());
        }
    }

    #[test]
    fn an_action_in_iks_first_message_closes_the_connection() {
        let (pc, _rx) = pc();
        let phone = paired(&pc, Suite::X25519);
        let mut ch = Noise(Arc::clone(&pc)).start().unwrap();
        let act = br#"{"type":"act","id":"a1","based_on":{"kind":"state","rev":1},"msg":{"type":"interrupt","session_id":2}}"#;
        let (_, f1) = ik(&pc, Suite::X25519, &phone, act);
        assert!(ch.open(&f1).is_err());
        assert!(!ch.ready() && ch.device().is_none());
    }

    #[test]
    fn a_revoked_device_fails_its_next_frame_both_ways() {
        let (pc, _rx) = pc();
        let phone = paired(&pc, Suite::X25519);
        let mut ch = Noise(Arc::clone(&pc)).start().unwrap();
        let (mut hs, f1) = ik(&pc, Suite::X25519, &phone, &[]);
        let Opened::Handshake { reply: Some(m2) } = ch.open(&f1).unwrap() else { panic!() };
        noise::read(&mut hs, &m2).unwrap();
        let mut t = Transport::new(hs).unwrap();
        pc.control(ToBridge::Devices { devices: vec![] });
        assert!(!ch.still_paired());
        assert!(ch.seal("anything").is_err(), "a frame sealed for a revoked device");
        assert!(ch.open(&t.seal(b"{}").unwrap()[0]).is_err());
    }

    /// The phone's side of a pairing handshake up to its third message.
    fn pair_frames(pc: &Pc, mode: Mode, secret: &[u8], ch: &mut dyn Channel) -> Result<Opened> {
        let header = Header { kind: Kind::Pair, suite: Suite::X25519, mode: Some(mode) };
        let mut hs = noise::initiator(&header, &noise::generate(Suite::X25519).unwrap(), None, Some(&noise::psk(secret, mode)), None).unwrap();
        let f1 = [&header.bytes()[..], &noise::write(&mut hs, &[]).unwrap()].concat();
        let Opened::Handshake { reply: Some(m2) } = ch.open(&f1)? else { bail!("no second message") };
        noise::read(&mut hs, &m2)?;
        let _ = pc;
        ch.open(&noise::write(&mut hs, br#"{"name":"Test \u0007phone"}"#)?)
    }

    #[test]
    fn pairing_with_the_typed_code_or_the_qr_waits_for_pair_and_a_wrong_code_takes_a_try() {
        let (pc, mut rx) = pc();
        pc.control(ToBridge::PairStart { offer_id: "po-1".into() });
        let Ok(FromBridge::Offer { secret, code, .. }) = rx.try_recv() else { panic!() };
        let kind = Noise(Arc::clone(&pc));
        let mut ch = kind.start().unwrap();
        assert!(pair_frames(&pc, Mode::Code, b"ZZZZZZZZZZ", &mut *ch).is_err(), "a wrong code");
        drop(ch);
        let mut ch = kind.start().unwrap();
        let opened = pair_frames(&pc, Mode::Code, code.0.as_bytes(), &mut *ch).unwrap();
        assert!(matches!(opened, Opened::PairPending { ref offer_id, .. } if offer_id == "po-1"));
        assert!(!ch.ready(), "a pairing channel never takes an action");
        let Ok(FromBridge::Pending { name, sas, .. }) = rx.try_recv() else { panic!() };
        assert_eq!((name.as_str(), sas.len()), ("Test phone", 6));
        // The QR's secret, on a new offer.
        drop(ch);
        assert!(matches!(rx.try_recv(), Ok(FromBridge::Ended { reason: PairEnd::Left, .. })));
        pc.control(ToBridge::PairStart { offer_id: "po-2".into() });
        let Ok(FromBridge::Offer { secret: s2, .. }) = rx.try_recv() else { panic!() };
        assert_ne!(s2, secret);
        let mut ch = kind.start().unwrap();
        let raw = B64.decode(&s2.0).unwrap();
        assert!(matches!(pair_frames(&pc, Mode::Qr, &raw, &mut *ch).unwrap(), Opened::PairPending { .. }));
    }
}
