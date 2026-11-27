//! The channel's cryptography (the plan's CP4, §2.2 and §2.3), through `snow`: nothing here is a
//! primitive of its own. What this file adds is only the framing around Noise's messages.
//!
//! - **The first frame** of a connection is a 4-byte header, then Noise's first message:
//!   `[version 1, kind (1 pair | 2 connect), suite (1 X25519 | 2 P-256), mode (pair: 1 QR | 2
//!   typed code; connect: 0)]`. The header is in the prologue, so a changed header fails the
//!   handshake. Every later frame is a Noise message as it is.
//! - **Pairing** is `Noise_XXpsk3_<suite>_AESGCM_SHA256`, the PSK from HKDF-SHA-256 of the QR's
//!   secret or the typed code ([`psk`]); **each connection** is `Noise_IK_<suite>_AESGCM_SHA256`
//!   (the phone knows the PC's static key from pairing). The PC is always the responder.
//! - **The SAS** ([`sas`]): six digits from HKDF-SHA-256 of the handshake hash, `kaava-sas-v1`.
//! - **Transport frames** ([`Transport`]): AES-256-GCM under the handshake's split keys, the nonce
//!   Noise's own counter, so a frame replayed, reordered, dropped or sealed again under a nonce
//!   already used fails to open, and the connection closes. Inside: `[flags (0 last | 1 more),
//!   length (u16 BE), data, zero padding]`, padded so each frame is one of [`BUCKETS`]; a longer
//!   message goes in several frames, up to [`MAX_MESSAGE`].

use anyhow::{Context, Result, anyhow, bail, ensure};
use hkdf::Hkdf;
use kaava_ipc::Suite;
use sha2::Sha256;
use snow::{HandshakeState, TransportState, params::NoiseParams};
use zeroize::Zeroizing;

/// The header's version byte.
pub const VERSION: u8 = 1;
/// The first frame's header length.
pub const HEADER_LEN: usize = 4;
/// What every handshake's prologue starts with (then the header's 4 bytes).
pub const PROLOGUE: &[u8] = b"kaava-channel-v1";
/// The pairing PSK's HKDF salt.
pub const PSK_SALT: &[u8] = b"kaava-pair-v1";
/// The SAS's HKDF info.
pub const SAS_INFO: &[u8] = b"kaava-sas-v1";
/// Noise's largest message.
pub const MAX_NOISE: usize = 65_535;
/// AES-GCM's tag.
pub const TAG: usize = 16;
/// A transport frame's sizes (§2.3: 256 B, 1 KiB, 4 KiB, 16 KiB, 64 KiB, the last Noise's limit).
pub const BUCKETS: [usize; 5] = [256, 1024, 4096, 16384, MAX_NOISE];
/// The plaintext header inside a transport frame: flags and length.
const INNER: usize = 3;
/// The most data one frame carries.
pub const MAX_CHUNK: usize = MAX_NOISE - TAG - INNER;
/// The longest message, all its frames together (a Peek frame or a long list fits many times).
pub const MAX_MESSAGE: usize = 2 << 20;

/// What a connection is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `Noise_XXpsk3`: a phone pairing with a code.
    Pair,
    /// `Noise_IK`: a paired phone connecting.
    Connect,
}

/// Which secret a pairing proves knowledge of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The QR's 16-byte secret.
    Qr,
    /// The typed 10-character code.
    Code,
}

/// The first frame's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub kind: Kind,
    pub suite: Suite,
    /// `Some` for a pairing only.
    pub mode: Option<Mode>,
}

impl Header {
    pub fn bytes(&self) -> [u8; HEADER_LEN] {
        let kind = match self.kind {
            Kind::Pair => 1,
            Kind::Connect => 2,
        };
        let suite = match self.suite {
            Suite::X25519 => 1,
            Suite::P256 => 2,
        };
        let mode = match self.mode {
            None => 0,
            Some(Mode::Qr) => 1,
            Some(Mode::Code) => 2,
        };
        [VERSION, kind, suite, mode]
    }

    /// Reads a first frame's header; the rest is Noise's first message. Anything else is refused.
    pub fn parse(frame: &[u8]) -> Result<(Header, &[u8])> {
        ensure!(frame.len() > HEADER_LEN, "a first frame too short");
        let (h, rest) = frame.split_at(HEADER_LEN);
        ensure!(h[0] == VERSION, "channel version {}", h[0]);
        let suite = match h[2] {
            1 => Suite::X25519,
            2 => Suite::P256,
            s => bail!("suite {s}"),
        };
        let header = match (h[1], h[3]) {
            (1, 1) => Header { kind: Kind::Pair, suite, mode: Some(Mode::Qr) },
            (1, 2) => Header { kind: Kind::Pair, suite, mode: Some(Mode::Code) },
            (2, 0) => Header { kind: Kind::Connect, suite, mode: None },
            (k, m) => bail!("kind {k} mode {m}"),
        };
        Ok((header, rest))
    }

    /// The handshake's prologue: [`PROLOGUE`], then the header.
    pub fn prologue(&self) -> Vec<u8> {
        [PROLOGUE, &self.bytes()[..]].concat()
    }

    /// The Noise protocol name.
    pub fn params(&self) -> NoiseParams {
        let pattern = match self.kind {
            Kind::Pair => "XXpsk3",
            Kind::Connect => "IK",
        };
        format!("Noise_{pattern}_{}_AESGCM_SHA256", self.suite.noise()).parse().expect("a protocol name snow knows")
    }
}

/// The pairing PSK: HKDF-SHA-256 (salt [`PSK_SALT`]) of the QR's secret or the typed code's
/// ASCII, `info` naming which, so neither can stand in for the other.
pub fn psk(secret: &[u8], mode: Mode) -> Zeroizing<[u8; 32]> {
    let info: &[u8] = match mode {
        Mode::Qr => b"psk:qr",
        Mode::Code => b"psk:code",
    };
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(PSK_SALT), secret).expand(info, &mut out[..]).expect("32 bytes is a valid length");
    out
}

/// The six digits both screens show (§2.2, CP5): HKDF-SHA-256 of the handshake hash, info
/// [`SAS_INFO`], 4 bytes as a big-endian number, modulo a million, zero-padded.
pub fn sas(handshake_hash: &[u8]) -> String {
    let mut out = [0u8; 4];
    Hkdf::<Sha256>::new(None, handshake_hash).expand(SAS_INFO, &mut out).expect("4 bytes is a valid length");
    format!("{:06}", u32::from_be_bytes(out) % 1_000_000)
}

/// A static key pair for `suite`, made from the OS's random numbers.
pub fn generate(suite: Suite) -> Result<Zeroizing<Vec<u8>>> {
    let header = Header { kind: Kind::Connect, suite, mode: None };
    let k = snow::Builder::new(header.params()).generate_keypair().map_err(|e| anyhow!("make a key: {e}"))?;
    Ok(Zeroizing::new(k.private))
}

/// Whether `private` is a valid private key for `suite` (32 bytes; for P-256 a scalar in range).
pub fn private_ok(suite: Suite, private: &[u8]) -> bool {
    match suite {
        Suite::X25519 => private.len() == 32,
        Suite::P256 => private.len() == 32 && p256::SecretKey::from_slice(private).is_ok(),
    }
}

/// The public key of a valid private key ([`private_ok`]).
pub fn public(suite: Suite, private: &[u8]) -> Result<Vec<u8>> {
    use snow::resolvers::CryptoResolver;
    ensure!(private_ok(suite, private), "not a {} private key", suite.as_str());
    let header = Header { kind: Kind::Connect, suite, mode: None };
    let mut dh = snow::resolvers::DefaultResolver.resolve_dh(&header.params().dh).context("no such curve")?;
    dh.set(private);
    Ok(dh.pubkey().to_vec())
}

/// A responder's handshake for `header`, with the PC's static key for its suite and, for a
/// pairing, the PSK.
pub fn responder(header: &Header, private: &[u8], psk: Option<&[u8; 32]>) -> Result<HandshakeState> {
    let prologue = header.prologue();
    let mut b = snow::Builder::new(header.params()).prologue(&prologue)?.local_private_key(private)?;
    if let Some(psk) = psk {
        b = b.psk(3, psk)?;
    }
    Ok(b.build_responder()?)
}

/// An initiator's handshake: the phone's side, for the bridge's own tests and the interop
/// vectors (the PWA's is `apps/phone/src/channel/noise.ts`).
pub fn initiator(header: &Header, private: &[u8], pc_public: Option<&[u8]>, psk: Option<&[u8; 32]>, ephemeral: Option<&[u8]>) -> Result<HandshakeState> {
    let prologue = header.prologue();
    let mut b = snow::Builder::new(header.params()).prologue(&prologue)?.local_private_key(private)?;
    if let Some(rs) = pc_public {
        b = b.remote_public_key(rs)?;
    }
    if let Some(psk) = psk {
        b = b.psk(3, psk)?;
    }
    if let Some(e) = ephemeral {
        b = b.fixed_ephemeral_key_for_testing_only(e);
    }
    Ok(b.build_initiator()?)
}

/// Writes a handshake message with `payload`.
pub fn write(hs: &mut HandshakeState, payload: &[u8]) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; MAX_NOISE];
    let n = hs.write_message(payload, &mut buf).map_err(|e| anyhow!("handshake: {e}"))?;
    buf.truncate(n);
    Ok(buf)
}

/// Reads a handshake message; its payload. Any failure (a wrong PSK, a key no one paired, a
/// changed byte) is an error.
pub fn read(hs: &mut HandshakeState, message: &[u8]) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; MAX_NOISE];
    let n = hs.read_message(message, &mut buf).map_err(|e| anyhow!("handshake: {e}"))?;
    buf.truncate(n);
    Ok(buf)
}

/// The smallest bucket a frame of `plain` bytes of plaintext fits.
pub fn bucket(plain: usize) -> usize {
    let want = plain + TAG;
    BUCKETS.into_iter().find(|b| *b >= want).unwrap_or(MAX_NOISE)
}

/// A finished handshake's transport: messages to frames and back.
pub struct Transport {
    state: TransportState,
    partial: Vec<u8>,
}

impl Transport {
    pub fn new(hs: HandshakeState) -> Result<Self> {
        Ok(Self { state: hs.into_transport_mode().map_err(|e| anyhow!("handshake: {e}"))?, partial: Vec::new() })
    }

    /// The other side's static key.
    pub fn remote_static(&self) -> Option<&[u8]> {
        self.state.get_remote_static()
    }

    /// One message as its frames, each sealed under the next nonce.
    pub fn seal(&mut self, message: &[u8]) -> Result<Vec<Vec<u8>>> {
        ensure!(message.len() <= MAX_MESSAGE, "a message of {} bytes", message.len());
        let mut frames = Vec::new();
        let mut chunks = message.chunks(MAX_CHUNK).peekable();
        if message.is_empty() {
            frames.push(self.seal_one(&[], false)?);
        }
        while let Some(chunk) = chunks.next() {
            frames.push(self.seal_one(chunk, chunks.peek().is_some())?);
        }
        Ok(frames)
    }

    fn seal_one(&mut self, data: &[u8], more: bool) -> Result<Vec<u8>> {
        let size = bucket(INNER + data.len());
        let mut plain = Zeroizing::new(vec![0u8; size - TAG]);
        plain[0] = u8::from(more);
        plain[1..3].copy_from_slice(&(data.len() as u16).to_be_bytes());
        plain[3..3 + data.len()].copy_from_slice(data);
        let mut out = vec![0u8; size];
        let n = self.state.write_message(&plain, &mut out).map_err(|e| anyhow!("seal: {e}"))?;
        debug_assert_eq!(n, size);
        out.truncate(n);
        Ok(out)
    }

    /// One frame: `Some(message)` when it was a message's last, `None` when more are to come. Any
    /// frame that doesn't open under the next nonce, or isn't of the shape above, is an error, and
    /// the connection closes.
    pub fn open(&mut self, frame: &[u8]) -> Result<Option<Vec<u8>>> {
        ensure!(BUCKETS.contains(&frame.len()), "a frame of {} bytes is no bucket", frame.len());
        let mut plain = Zeroizing::new(vec![0u8; frame.len()]);
        let n = self.state.read_message(frame, &mut plain).map_err(|_| anyhow!("a frame did not open"))?;
        ensure!(n >= INNER, "a frame too short");
        let more = match plain[0] {
            0 => false,
            1 => true,
            f => bail!("flags {f}"),
        };
        let len = u16::from_be_bytes([plain[1], plain[2]]) as usize;
        ensure!(INNER + len <= n, "a length past the frame");
        ensure!(self.partial.len() + len <= MAX_MESSAGE, "a message longer than {MAX_MESSAGE} bytes");
        self.partial.extend_from_slice(&plain[INNER..INNER + len]);
        if more { Ok(None) } else { Ok(Some(std::mem::take(&mut self.partial))) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(suite: Suite) -> (Transport, Transport, String, String) {
        let header = Header { kind: Kind::Pair, suite, mode: Some(Mode::Code) };
        let pc = generate(suite).unwrap();
        let phone = generate(suite).unwrap();
        let key = psk(b"ABCDEFGHJK", Mode::Code);
        let mut r = responder(&header, &pc, Some(&key)).unwrap();
        let mut i = initiator(&header, &phone, None, Some(&key), None).unwrap();
        let m1 = write(&mut i, &[]).unwrap();
        read(&mut r, &m1).unwrap();
        let m2 = write(&mut r, &[]).unwrap();
        read(&mut i, &m2).unwrap();
        let m3 = write(&mut i, b"{}").unwrap();
        assert_eq!(read(&mut r, &m3).unwrap(), b"{}");
        let (si, sr) = (sas(i.get_handshake_hash()), sas(r.get_handshake_hash()));
        (Transport::new(i).unwrap(), Transport::new(r).unwrap(), si, sr)
    }

    #[test]
    fn both_suites_pair_and_their_sas_agree() {
        for suite in Suite::ALL {
            let (mut i, mut r, si, sr) = pair(suite);
            assert_eq!(si, sr);
            assert_eq!(si.len(), 6);
            let f = i.seal(b"hello").unwrap();
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].len(), 256, "padded to the first bucket");
            assert_eq!(r.open(&f[0]).unwrap().as_deref(), Some(&b"hello"[..]));
        }
    }

    #[test]
    fn a_wrong_psk_fails_the_third_message() {
        let header = Header { kind: Kind::Pair, suite: Suite::X25519, mode: Some(Mode::Code) };
        let mut r = responder(&header, &generate(Suite::X25519).unwrap(), Some(&psk(b"ABCDEFGHJK", Mode::Code))).unwrap();
        let mut i = initiator(&header, &generate(Suite::X25519).unwrap(), None, Some(&psk(b"ABCDEFGHJM", Mode::Code)), None).unwrap();
        read(&mut r, &write(&mut i, &[]).unwrap()).unwrap();
        read(&mut i, &write(&mut r, &[]).unwrap()).unwrap();
        assert!(read(&mut r, &write(&mut i, &[]).unwrap()).is_err());
        // The QR's secret and the typed code never stand in for each other.
        assert_ne!(*psk(b"ABCDEFGHJK", Mode::Code), *psk(b"ABCDEFGHJK", Mode::Qr));
    }

    #[test]
    fn frames_are_bucketed_and_long_messages_split_and_join() {
        let (mut i, mut r, ..) = pair(Suite::X25519);
        for (len, want) in [(0, 256), (237, 256), (238, 1024), (1005, 1024), (1006, 4096), (MAX_CHUNK, MAX_NOISE)] {
            let f = i.seal(&vec![7u8; len]).unwrap();
            assert_eq!((len, f.iter().map(Vec::len).collect::<Vec<_>>()), (len, vec![want]));
            assert_eq!(r.open(&f[0]).unwrap().unwrap().len(), len);
        }
        let long = (0..(MAX_CHUNK * 2 + 10)).map(|n| n as u8).collect::<Vec<_>>();
        let frames = i.seal(&long).unwrap();
        assert_eq!(frames.iter().map(Vec::len).collect::<Vec<_>>(), [MAX_NOISE, MAX_NOISE, 256]);
        assert_eq!(r.open(&frames[0]).unwrap(), None);
        assert_eq!(r.open(&frames[1]).unwrap(), None);
        assert_eq!(r.open(&frames[2]).unwrap().unwrap(), long);
        assert!(i.seal(&vec![0u8; MAX_MESSAGE + 1]).is_err());
    }

    #[test]
    fn a_replayed_reordered_or_changed_frame_fails() {
        let (mut i, mut r, ..) = pair(Suite::P256);
        let a = i.seal(b"a").unwrap().remove(0);
        let b = i.seal(b"b").unwrap().remove(0);
        // Reordered: b under a's nonce.
        assert!(r.open(&b).is_err());
        let (mut i, mut r, ..) = pair(Suite::X25519);
        let a2 = i.seal(b"a").unwrap().remove(0);
        assert!(r.open(&a2).unwrap().is_some());
        assert!(r.open(&a2).is_err(), "replayed");
        let mut c = i.seal(b"c").unwrap().remove(0);
        c[40] ^= 1;
        assert!(r.open(&c).is_err(), "a flipped bit");
        let _ = a;
    }

    #[test]
    fn the_header_is_strict_and_in_the_prologue() {
        for h in [
            Header { kind: Kind::Pair, suite: Suite::X25519, mode: Some(Mode::Qr) },
            Header { kind: Kind::Pair, suite: Suite::P256, mode: Some(Mode::Code) },
            Header { kind: Kind::Connect, suite: Suite::P256, mode: None },
        ] {
            let mut f = h.bytes().to_vec();
            f.push(9);
            assert_eq!(Header::parse(&f).unwrap(), (h, &[9u8][..]));
        }
        for bad in [[2, 1, 1, 1], [1, 3, 1, 1], [1, 1, 3, 1], [1, 1, 1, 0], [1, 2, 1, 1], [1, 1, 1, 3]] {
            assert!(Header::parse(&[&bad[..], &[0]].concat()).is_err(), "{bad:?}");
        }
        assert!(Header::parse(&[1, 1, 1, 1]).is_err(), "no message after it");
        assert_eq!(Header { kind: Kind::Connect, suite: Suite::X25519, mode: None }.params().name, "Noise_IK_25519_AESGCM_SHA256");
    }

    #[test]
    fn keys_are_checked() {
        for suite in Suite::ALL {
            let k = generate(suite).unwrap();
            assert!(private_ok(suite, &k));
            assert_eq!(public(suite, &k).unwrap().len(), suite.public_len());
        }
        assert!(!private_ok(Suite::P256, &[0xff; 32]), "a P-256 scalar out of range");
        assert!(!private_ok(Suite::P256, &[0; 32]));
        assert!(!private_ok(Suite::X25519, &[1; 31]));
        assert!(public(Suite::P256, &[0xff; 32]).is_err());
    }
}
