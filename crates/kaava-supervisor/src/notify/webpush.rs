//! Web Push's message encryption and signature (the phone companion plan, CP8, §2.8, Task 10).
//!
//! - **RFC 8291** ([`encrypt`]): the payload is encrypted to the browser's subscription keys with
//!   the `aes128gcm` content coding (RFC 8188), one record: a fresh P-256 key and a fresh 16-byte
//!   salt for every message, ECDH with the browser's key, HKDF-SHA-256 with its auth secret, then
//!   AES-128-GCM. The push service (Apple's, Google's, Mozilla's) carries ciphertext only.
//! - **RFC 8292** ([`Vapid`]): each request carries a JWT signed ES256 with the PC's own VAPID key
//!   (`Authorization: vapid t=<jwt>, k=<public key>`), its `aud` the endpoint's origin, valid
//!   [`JWT_HOURS`] hours. The private key lives sealed in `state.db` (`state/phone.rs`).
//! - **Where:** [`endpoint`] takes only `https` to a push service on
//!   [`kaava_ipc::push_host_ok`]'s list, port 443 (plain `http` to this PC only in a test).
//!
//! Composed from RustCrypto's primitives (`p256`, `hkdf`, `aes-gcm`, `sha2`): nothing here is a
//! primitive of its own. RFC 8291's own example is the unit test.

use aes_gcm::{
    Aes128Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use anyhow::{Result, anyhow, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use hkdf::Hkdf;
use kaava_ipc::PhonePushRefusal;
use p256::{
    PublicKey, SecretKey,
    ecdsa::{Signature, SigningKey, signature::Signer},
    elliptic_curve::sec1::ToEncodedPoint,
};
use sha2::Sha256;

use super::egress::{Request, Url};

/// The record size the header names (RFC 8291 §4: the example's 4096). A payload is one record.
pub const RECORD_SIZE: u32 = 4096;
/// The longest plaintext one record holds: the record size, less the padding delimiter and the
/// tag (16), and the header (86 bytes) that RFC 8291 §4 counts against 4096.
pub const MAX_PLAINTEXT: usize = 3993;
/// How long a VAPID JWT is valid (RFC 8292 §2: at most 24 hours).
pub const JWT_HOURS: u64 = 12;
/// How long the push service keeps a message for a phone that's offline (seconds).
pub const TTL: u32 = 3600;
/// Who to contact about these pushes (RFC 8292's `sub`): no person's address, never the user's.
pub const SUBJECT: &str = "mailto:kaava-push@users.noreply.github.com";

/// The PC's VAPID key (P-256).
pub struct Vapid {
    key: SigningKey,
}

impl Vapid {
    /// From its 32-byte private scalar.
    pub fn from_secret(secret: &[u8]) -> Result<Self> {
        let s = SecretKey::from_slice(secret).map_err(|_| anyhow!("a VAPID key of another shape"))?;
        Ok(Vapid { key: SigningKey::from(s) })
    }

    /// A new key from Windows' generator: its private scalar (to be sealed) and the key.
    pub fn generate() -> Result<(Vec<u8>, Self)> {
        let secret = random_scalar()?;
        let v = Self::from_secret(secret.to_bytes().as_slice())?;
        Ok((secret.to_bytes().to_vec(), v))
    }

    /// Its public key, 65 bytes uncompressed.
    pub fn public(&self) -> Vec<u8> {
        self.key.verifying_key().to_encoded_point(false).as_bytes().to_vec()
    }

    /// Its public key, base64url (the phone's `applicationServerKey`).
    pub fn public_b64(&self) -> String {
        B64.encode(self.public())
    }

    /// The signed JWT for a push to `endpoint` at `now_s` (Unix seconds).
    pub fn jwt(&self, endpoint: &Url, now_s: u64) -> String {
        let aud = endpoint.origin().ascii_serialization();
        let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64.encode(serde_json::json!({ "aud": aud, "exp": now_s + JWT_HOURS * 3600, "sub": SUBJECT }).to_string());
        let signing_input = format!("{header}.{claims}");
        let sig: Signature = self.key.sign(signing_input.as_bytes());
        format!("{signing_input}.{}", B64.encode(sig.to_bytes()))
    }

    /// The `Authorization` header's value (RFC 8292 §3).
    pub fn authorization(&self, endpoint: &Url, now_s: u64) -> String {
        format!("vapid t={}, k={}", self.jwt(endpoint, now_s), self.public_b64())
    }
}

fn random_scalar() -> Result<SecretKey> {
    for _ in 0..8 {
        let mut b = [0u8; 32];
        crate::state::seal::random(&mut b)?;
        let k = SecretKey::from_slice(&b);
        crate::environment::zero_bytes(&mut b);
        if let Ok(k) = k {
            return Ok(k);
        }
    }
    Err(anyhow!("no P-256 key could be made"))
}

/// A subscription's keys, decoded and checked: the browser's P-256 public key and its auth secret.
pub struct Keys {
    pub p256dh: PublicKey,
    pub auth: [u8; 16],
}

impl Keys {
    pub fn decode(p256dh: &str, auth: &str) -> Result<Self, PhonePushRefusal> {
        let pk = B64.decode(p256dh.trim_end_matches('=')).map_err(|_| PhonePushRefusal::Shape)?;
        let auth = B64.decode(auth.trim_end_matches('=')).map_err(|_| PhonePushRefusal::Shape)?;
        if pk.len() != 65 || pk[0] != 4 {
            return Err(PhonePushRefusal::Shape);
        }
        let p256dh = PublicKey::from_sec1_bytes(&pk).map_err(|_| PhonePushRefusal::Shape)?;
        let auth: [u8; 16] = auth.try_into().map_err(|_| PhonePushRefusal::Shape)?;
        Ok(Keys { p256dh, auth })
    }
}

/// Where a push may go: `https`, port 443, a host on [`kaava_ipc::push_host_ok`]'s list, no user
/// or password, at most [`kaava_ipc::phone_push::MAX_ENDPOINT`] bytes. With `test`, also plain
/// `http` to `127.0.0.1` (a test's stand-in push service).
pub fn endpoint(raw: &str, test: bool) -> Result<Url, PhonePushRefusal> {
    if raw.len() > kaava_ipc::phone_push::MAX_ENDPOINT {
        return Err(PhonePushRefusal::Shape);
    }
    let url = Url::parse(raw).map_err(|_| PhonePushRefusal::Shape)?;
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(PhonePushRefusal::Host);
    }
    let host = url.host_str().unwrap_or_default();
    let ok = match url.scheme() {
        "https" => kaava_ipc::push_host_ok(host) && url.port_or_known_default() == Some(443),
        "http" => test && host == "127.0.0.1",
        _ => false,
    };
    if ok { Ok(url) } else { Err(PhonePushRefusal::Host) }
}

/// RFC 8291 §3.4's key and nonce for `ecdh_secret`, the two public keys and `salt`.
fn cek_nonce(ecdh_secret: &[u8], auth: &[u8], ua_public: &[u8], as_public: &[u8], salt: &[u8]) -> Result<([u8; 16], [u8; 12])> {
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(as_public);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), ecdh_secret).expand(&key_info, &mut ikm).map_err(|_| anyhow!("hkdf"))?;
    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    crate::environment::zero_bytes(&mut ikm);
    let (mut cek, mut nonce) = ([0u8; 16], [0u8; 12]);
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut cek).map_err(|_| anyhow!("hkdf"))?;
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce).map_err(|_| anyhow!("hkdf"))?;
    Ok((cek, nonce))
}

/// `plaintext` encrypted to `keys` (RFC 8291, `aes128gcm`, one record), with the sender's
/// ephemeral key `as_secret` and `salt` given: the request's whole body.
pub fn encrypt_with(keys: &Keys, plaintext: &[u8], as_secret: &SecretKey, salt: &[u8; 16]) -> Result<Vec<u8>> {
    ensure!(plaintext.len() <= MAX_PLAINTEXT, "a push of {} bytes is longer than one record", plaintext.len());
    let ua_public = keys.p256dh.to_encoded_point(false);
    let as_public = as_secret.public_key().to_encoded_point(false);
    let shared = p256::ecdh::diffie_hellman(as_secret.to_nonzero_scalar(), keys.p256dh.as_affine());
    let (cek, nonce) = cek_nonce(shared.raw_secret_bytes().as_slice(), &keys.auth, ua_public.as_bytes(), as_public.as_bytes(), salt)?;
    // The last (and only) record's padding delimiter is 2 (RFC 8188 §2), with no padding after it.
    let mut record = plaintext.to_vec();
    record.push(2);
    let sealed = Aes128Gcm::new_from_slice(&cek).map_err(|_| anyhow!("aes"))?.encrypt(Nonce::from_slice(&nonce), Payload { msg: &record, aad: b"" }).map_err(|_| anyhow!("aes-gcm"))?;
    crate::environment::zero_bytes(&mut record);
    let mut body = Vec::with_capacity(86 + sealed.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(as_public.as_bytes().len() as u8);
    body.extend_from_slice(as_public.as_bytes());
    body.extend_from_slice(&sealed);
    Ok(body)
}

/// `plaintext` encrypted to `keys` with a fresh key and salt.
pub fn encrypt(keys: &Keys, plaintext: &[u8]) -> Result<Vec<u8>> {
    let as_secret = random_scalar()?;
    let mut salt = [0u8; 16];
    crate::state::seal::random(&mut salt)?;
    encrypt_with(keys, plaintext, &as_secret, &salt)
}

/// How soon the phone should be woken (RFC 8030 §5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    Normal,
    High,
}

/// The POST for one push: `body` from [`encrypt`], signed by `vapid`.
pub fn request(url: &Url, body: Vec<u8>, vapid: &Vapid, now_s: u64, urgency: Urgency) -> Request {
    let headers = vec![
        ("content-encoding", "aes128gcm".to_owned()),
        ("ttl", TTL.to_string()),
        ("urgency", if urgency == Urgency::High { "high" } else { "normal" }.to_owned()),
    ];
    let secret = Some(("authorization".to_owned(), crate::environment::SecretValue::new(vapid.authorization(url, now_s))));
    Request { url: url.clone(), content_type: "application/octet-stream", headers, secret, body }
}

/// RFC 8291 §3.4 on the browser's side, for tests and the stand-in push service: `body` opened
/// with the browser's private key and auth secret, and the padding delimiter checked.
pub fn decrypt(body: &[u8], ua_secret: &SecretKey, auth: &[u8; 16]) -> Result<Vec<u8>> {
    ensure!(body.len() > 86 + 16, "too short");
    let (salt, rest) = body.split_at(16);
    let rs = u32::from_be_bytes(rest[..4].try_into()?);
    ensure!(rs >= 18, "record size");
    let idlen = rest[4] as usize;
    ensure!(idlen == 65, "key id length");
    let as_public = &rest[5..5 + idlen];
    let sealed = &rest[5 + idlen..];
    let as_key = PublicKey::from_sec1_bytes(as_public).map_err(|_| anyhow!("sender key"))?;
    let shared = p256::ecdh::diffie_hellman(ua_secret.to_nonzero_scalar(), as_key.as_affine());
    let ua_public = ua_secret.public_key().to_encoded_point(false);
    let (cek, nonce) = cek_nonce(shared.raw_secret_bytes().as_slice(), auth, ua_public.as_bytes(), as_public, salt)?;
    let mut plain = Aes128Gcm::new_from_slice(&cek)?.decrypt(Nonce::from_slice(&nonce), Payload { msg: sealed, aad: b"" }).map_err(|_| anyhow!("does not open"))?;
    while plain.last() == Some(&0) {
        plain.pop();
    }
    ensure!(plain.pop() == Some(2), "not the last record's delimiter");
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use p256::ecdsa::{VerifyingKey, signature::Verifier};

    use super::*;

    fn b(s: &str) -> Vec<u8> {
        B64.decode(s).unwrap()
    }

    /// RFC 8291, Appendix A: the example's keys, salt and plaintext give its body byte for byte.
    #[test]
    fn rfc_8291s_own_example() {
        let as_secret = SecretKey::from_slice(&b("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        assert_eq!(as_secret.public_key().to_encoded_point(false).as_bytes(), b("BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"));
        let keys = Keys::decode("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "BTBZMqHH6r4Tts7J_aSIgg").unwrap();
        let salt: [u8; 16] = b("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let plain = b("V2hlbiBJIGdyb3cgdXAsIEkgd2FudCB0byBiZSBhIHdhdGVybWVsb24");
        assert_eq!(plain, b"When I grow up, I want to be a watermelon");
        let body = encrypt_with(&keys, &plain, &as_secret, &salt).unwrap();
        let mut want = b("DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8");
        want.extend(b("8pfeW0KbunFT06SuDKoJH9Ql87S1QUrdirN6GcG7sFz1y1sqLgVi1VhjVkHsUoEsbI_0LpXMuGvnzQ"));
        assert_eq!(body, want);
        // And the browser's side opens it.
        let ua = SecretKey::from_slice(&b("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")).unwrap();
        assert_eq!(decrypt(&body, &ua, &keys.auth).unwrap(), plain);
    }

    #[test]
    fn each_message_is_fresh_and_a_changed_byte_or_other_key_does_not_open() {
        let ua = random_scalar().unwrap();
        let mut auth = [0u8; 16];
        crate::state::seal::random(&mut auth).unwrap();
        let keys = Keys::decode(&B64.encode(ua.public_key().to_encoded_point(false).as_bytes()), &B64.encode(auth)).unwrap();
        let (one, two) = (encrypt(&keys, b"App \xc2\xb7 S02 Done").unwrap(), encrypt(&keys, b"App \xc2\xb7 S02 Done").unwrap());
        assert_ne!(one[..16], two[..16], "a fresh salt each time");
        assert_ne!(one[21..86], two[21..86], "a fresh sender key each time");
        assert_eq!(decrypt(&one, &ua, &auth).unwrap(), "App · S02 Done".as_bytes());
        assert!(!one.windows(3).any(|w| w == b"S02"), "the words are not in the body");
        let mut bad = one.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(decrypt(&bad, &ua, &auth).is_err());
        let mut other = auth;
        other[0] ^= 1;
        assert!(decrypt(&one, &ua, &other).is_err());
        // One record at most: the boundary.
        assert!(encrypt(&keys, &vec![b'x'; MAX_PLAINTEXT]).is_ok());
        assert!(encrypt(&keys, &vec![b'x'; MAX_PLAINTEXT + 1]).is_err());
    }

    #[test]
    fn the_vapid_jwt_is_es256_for_the_endpoints_origin() {
        let (secret, v) = Vapid::generate().unwrap();
        let again = Vapid::from_secret(&secret).unwrap();
        assert_eq!(v.public(), again.public());
        let url = Url::parse("https://web.push.apple.com/QGx0b2tlbg?x=1").unwrap();
        let auth = v.authorization(&url, 1_764_000_000);
        let (t, k) = auth.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!(k, v.public_b64());
        let parts: Vec<&str> = t.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(b(parts[0]), br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims: serde_json::Value = serde_json::from_slice(&b(parts[1])).unwrap();
        assert_eq!(claims, serde_json::json!({ "aud": "https://web.push.apple.com", "exp": 1_764_000_000 + 12 * 3600, "sub": SUBJECT }));
        let key = VerifyingKey::from_sec1_bytes(&b(k)).unwrap();
        let sig = Signature::from_slice(&b(parts[2])).unwrap();
        key.verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &sig).unwrap();
        assert!(key.verify(format!("{}.{}x", parts[0], parts[1]).as_bytes(), &sig).is_err());
    }

    #[test]
    fn endpoints_are_the_push_services_only() {
        assert!(endpoint("https://web.push.apple.com/QGx0b2tlbg", false).is_ok());
        assert!(endpoint("https://fcm.googleapis.com/fcm/send/abc", false).is_ok());
        assert!(endpoint("https://updates.push.services.mozilla.com/wpush/v2/x", false).is_ok());
        for bad in ["https://example.com/x", "https://web.push.apple.com.example.com/x", "http://web.push.apple.com/x", "https://web.push.apple.com:8443/x", "https://u:p@web.push.apple.com/x", "https://127.0.0.1/x", "http://127.0.0.1:9/x", "file:///C:/x", "ftp://fcm.googleapis.com/x"] {
            assert_eq!(endpoint(bad, false).unwrap_err(), PhonePushRefusal::Host, "{bad}");
        }
        assert!(endpoint("http://127.0.0.1:9/push/x", true).is_ok(), "a test's stand-in");
        assert!(endpoint("http://localhost:9/push/x", true).is_err());
        assert_eq!(endpoint("not a url", false).unwrap_err(), PhonePushRefusal::Shape);
        assert_eq!(endpoint(&format!("https://web.push.apple.com/{}", "x".repeat(1024)), false).unwrap_err(), PhonePushRefusal::Shape);
    }

    #[test]
    fn keys_are_checked() {
        let good = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
        assert!(Keys::decode(good, "BTBZMqHH6r4Tts7J_aSIgg").is_ok());
        assert!(Keys::decode(good, "BTBZMqHH6r4Tts7J_aSI").is_err(), "15 bytes of auth");
        assert!(Keys::decode(&good[..good.len() - 2], "BTBZMqHH6r4Tts7J_aSIgg").is_err());
        let off_curve = B64.encode([4u8; 65]);
        assert!(Keys::decode(&off_curve, "BTBZMqHH6r4Tts7J_aSIgg").is_err(), "not a point");
        assert!(Keys::decode("!!", "BTBZMqHH6r4Tts7J_aSIgg").is_err());
    }
}
