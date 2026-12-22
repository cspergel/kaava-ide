//! Sealing records: AES-256-GCM through Windows CNG (`bcrypt.dll`), under day keys that DPAPI wraps
//! (P1, the persistence research §4.1: DPAPI runs at about 22 MB/s, CNG's GCM at 5 GB/s).
//!
//! - **A record** is `nonce(12) | ciphertext | tag(16)`, with a fresh random nonce per seal. Its
//!   additional data names what it is: the record [`Kind`], its format, the session's UUID and the
//!   key id. So a record moved to another row, another kind or another key fails to open, as a
//!   damaged one does.
//! - **In a column** (a title, a command line, a brief) the record carries its key id in front:
//!   `1 | key id (i64 LE) | record` ([`Sealed::to_column`]). A snapshot's key id has a column of
//!   its own.
//! - **Wrapping** a day key ([`Wrap`]): DPAPI, CurrentUser scope, with `CRYPTPROTECT_UI_FORBIDDEN`
//!   (never a prompt) and the entropy `kaava-state-key-v1` (not a secret: it only keeps generic
//!   "decrypt every DPAPI blob" tools off). Behind a trait, so tests can count calls and see the
//!   flags.
//!
//! What it protects against, and what not, is in §4.1: other Windows users, a disk or backup read
//! without the user's password, and anything that greps the user's files; not a program running as
//! the user that calls DPAPI itself.

use anyhow::{Result, anyhow, bail};
use windows_sys::Win32::{
    Foundation::{GetLastError, LocalFree},
    Security::Cryptography::{
        BCRYPT_AES_GCM_ALG_HANDLE, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_KEY_HANDLE,
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptDecrypt, BCryptDestroyKey, BCryptEncrypt, BCryptGenRandom, BCryptGenerateSymmetricKey,
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

pub const NONCE_LEN: usize = 12;
pub const TAG_LEN: usize = 16;
pub const KEY_LEN: usize = 32;

/// DPAPI's entropy for day keys.
pub const ENTROPY: &[u8] = b"kaava-state-key-v1";

/// What a sealed record is: part of its additional data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    Snapshot = 1,
    Title = 2,
    Cmdline = 3,
    Brief = 4,
    Label = 5,
    // Append only: a kind's number is in every record sealed as it, so it is never reused or
    // renumbered.
    /// A timeline frame (src/timeline, the review plan's §2.5).
    Frame = 6,
    /// A timeline git point (the review plan's §2.5; timeline::points).
    GitPoint = 7,
    /// A version of a project's plan file (the controller plan, M1.5).
    PlanVersion = 8,
    /// A session's Remote Control link (the phone companion plan, CP13; remote_link.rs).
    RemoteLink = 9,
    /// A playbook run: its goal and step texts (the controller plan, M2.2; MC19; playbooks/store.rs).
    Run = 10,
    /// A capture of this PC's own page (the change-request plan, §3.7; mockups/capture.rs).
    Capture = 11,
    /// A mission's title and branch (kaava-native's next stretch, Step 2; mission_store.rs).
    Mission = 12,
    /// What a phone did: which one, in which tab (Kaava Remote; phone_log.rs).
    PhoneLog = 13,
}

/// A sealed record and the id of the key it is sealed under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub key_id: i64,
    /// `nonce | ciphertext | tag`.
    pub record: Vec<u8>,
}

/// Why a record did not open (P6: both are shown as a notice, never an error that stops anything).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// Its key is gone, or would not unwrap (another Windows sign-in, a reset password).
    Unreadable,
    /// The record was changed, cut short, or is not the record it was opened as.
    Damaged,
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            OpenError::Unreadable => "unreadable: its key is gone or would not unwrap",
            OpenError::Damaged => "damaged",
        })
    }
}

impl std::error::Error for OpenError {}

const COLUMN_VERSION: u8 = 1;

impl Sealed {
    /// The form kept in a sealed column: `1 | key id (i64 LE) | record`.
    pub fn to_column(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(9 + self.record.len());
        out.push(COLUMN_VERSION);
        out.extend_from_slice(&self.key_id.to_le_bytes());
        out.extend_from_slice(&self.record);
        out
    }

    /// Reads [`Self::to_column`]'s form; anything else is damaged.
    pub fn from_column(bytes: &[u8]) -> Result<Self, OpenError> {
        match bytes {
            [COLUMN_VERSION, rest @ ..] if rest.len() >= 8 + NONCE_LEN + TAG_LEN => {
                let (id, record) = rest.split_at(8);
                Ok(Sealed { key_id: i64::from_le_bytes(id.try_into().unwrap()), record: record.to_vec() })
            }
            _ => Err(OpenError::Damaged),
        }
    }
}

/// A key's bytes, zeroed when dropped.
pub struct KeyBytes(pub(crate) [u8; KEY_LEN]);

impl Drop for KeyBytes {
    fn drop(&mut self) {
        for b in self.0.iter_mut() {
            // SAFETY: a plain write through a valid reference; volatile so it is not optimized out.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

impl KeyBytes {
    /// A new random key.
    pub fn random() -> Result<Self> {
        let mut k = KeyBytes([0; KEY_LEN]);
        random(&mut k.0)?;
        Ok(k)
    }
}

/// Fills `buf` from the system's preferred random number generator.
pub fn random(buf: &mut [u8]) -> Result<()> {
    // SAFETY: `buf` is valid for its length; no algorithm handle with the system-preferred flag.
    let status = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status != 0 {
        bail!("BCryptGenRandom failed: 0x{:08x}", status as u32);
    }
    Ok(())
}

/// The additional data: what the record is, and under which key.
fn aad(kind: Kind, format: u32, session_uuid: &str, key_id: i64) -> Vec<u8> {
    let mut a = Vec::with_capacity(32 + session_uuid.len());
    a.extend_from_slice(b"kaava-seal-v1\0");
    a.push(kind as u8);
    a.extend_from_slice(&format.to_le_bytes());
    a.extend_from_slice(&key_id.to_le_bytes());
    a.extend_from_slice(&(session_uuid.len() as u32).to_le_bytes());
    a.extend_from_slice(session_uuid.as_bytes());
    a
}

/// A CNG AES-GCM key object for `key`, destroyed when dropped.
struct GcmKey(BCRYPT_KEY_HANDLE);

impl GcmKey {
    fn new(key: &KeyBytes) -> Result<Self> {
        let mut h: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
        // SAFETY: the AES-GCM pseudo-handle (Windows 10 and later); CNG manages the key object's
        // memory (null, 0); the secret is valid for its length.
        let status = unsafe { BCryptGenerateSymmetricKey(BCRYPT_AES_GCM_ALG_HANDLE, &mut h, std::ptr::null_mut(), 0, key.0.as_ptr(), KEY_LEN as u32, 0) };
        if status != 0 {
            bail!("BCryptGenerateSymmetricKey failed: 0x{:08x}", status as u32);
        }
        Ok(GcmKey(h))
    }
}

impl Drop for GcmKey {
    fn drop(&mut self) {
        // SAFETY: a key handle this value owns.
        unsafe { BCryptDestroyKey(self.0) };
    }
}

/// Seals `plain` as a record of `kind` and `format` for `session_uuid`, under key `key_id`.
pub fn seal(key: &KeyBytes, key_id: i64, kind: Kind, format: u32, session_uuid: &str, plain: &[u8]) -> Result<Sealed> {
    let mut nonce = [0u8; NONCE_LEN];
    random(&mut nonce)?;
    seal_with_nonce(key, key_id, kind, format, session_uuid, plain, nonce)
}

fn seal_with_nonce(key: &KeyBytes, key_id: i64, kind: Kind, format: u32, session_uuid: &str, plain: &[u8], mut nonce: [u8; NONCE_LEN]) -> Result<Sealed> {
    let gcm = GcmKey::new(key)?;
    let mut aad = aad(kind, format, session_uuid, key_id);
    let mut tag = [0u8; TAG_LEN];
    let mut record = vec![0u8; NONCE_LEN + plain.len() + TAG_LEN];
    record[..NONCE_LEN].copy_from_slice(&nonce);
    let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
        pbNonce: nonce.as_mut_ptr(),
        cbNonce: NONCE_LEN as u32,
        pbAuthData: aad.as_mut_ptr(),
        cbAuthData: aad.len() as u32,
        pbTag: tag.as_mut_ptr(),
        cbTag: TAG_LEN as u32,
        ..Default::default()
    };
    let mut written = 0u32;
    let out = &mut record[NONCE_LEN..NONCE_LEN + plain.len()];
    // SAFETY: every buffer is valid for the length passed and outlives the call; GCM takes no IV
    // here (the nonce is in `info`) and needs no padding.
    let status = unsafe {
        BCryptEncrypt(gcm.0, plain.as_ptr(), plain.len() as u32, (&info as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast(), std::ptr::null_mut(), 0, out.as_mut_ptr(), out.len() as u32, &mut written, 0)
    };
    if status != 0 || written as usize != plain.len() {
        bail!("BCryptEncrypt failed: 0x{:08x}", status as u32);
    }
    record[NONCE_LEN + plain.len()..].copy_from_slice(&tag);
    Ok(Sealed { key_id, record })
}

/// Opens a record sealed by [`seal`] with the same kind, format, session and key; anything else,
/// or a changed or cut-short record, is [`OpenError::Damaged`].
pub fn open(key: &KeyBytes, sealed: &Sealed, kind: Kind, format: u32, session_uuid: &str) -> Result<Vec<u8>, OpenError> {
    let r = &sealed.record;
    if r.len() < NONCE_LEN + TAG_LEN {
        return Err(OpenError::Damaged);
    }
    let gcm = GcmKey::new(key).map_err(|_| OpenError::Unreadable)?;
    let mut nonce: [u8; NONCE_LEN] = r[..NONCE_LEN].try_into().unwrap();
    let mut tag: [u8; TAG_LEN] = r[r.len() - TAG_LEN..].try_into().unwrap();
    let cipher = &r[NONCE_LEN..r.len() - TAG_LEN];
    let mut aad = aad(kind, format, session_uuid, sealed.key_id);
    let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
        pbNonce: nonce.as_mut_ptr(),
        cbNonce: NONCE_LEN as u32,
        pbAuthData: aad.as_mut_ptr(),
        cbAuthData: aad.len() as u32,
        pbTag: tag.as_mut_ptr(),
        cbTag: TAG_LEN as u32,
        ..Default::default()
    };
    let mut plain = vec![0u8; cipher.len()];
    let mut written = 0u32;
    // SAFETY: as in `seal_with_nonce`.
    let status = unsafe {
        BCryptDecrypt(gcm.0, cipher.as_ptr(), cipher.len() as u32, (&info as *const BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast(), std::ptr::null_mut(), 0, plain.as_mut_ptr(), plain.len() as u32, &mut written, 0)
    };
    // STATUS_AUTH_TAG_MISMATCH (0xC000A002) is the usual failure: changed, or not this record.
    if status == 0 && written as usize == cipher.len() { Ok(plain) } else { Err(OpenError::Damaged) }
}

/// Wraps and unwraps day keys (DPAPI in the supervisor; a counting or failing stand-in in tests).
/// Errors are the Windows error code only.
pub trait Wrap: Send + Sync {
    fn protect(&self, plain: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32>;
    fn unprotect(&self, wrapped: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32>;
}

/// The flags every DPAPI call gets: never a prompt (P6: startup never blocks or prompts).
pub const DPAPI_FLAGS: u32 = CRYPTPROTECT_UI_FORBIDDEN;

/// DPAPI, CurrentUser scope.
pub struct Dpapi;

fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr().cast_mut() }
}

/// Copies DPAPI's output, zeroes it (an unwrapped key is plaintext) and frees it.
fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: DPAPI's output buffer, valid for `cbData` bytes, LocalAlloc'd for us to free.
    unsafe {
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        for i in 0..out.cbData as usize {
            // Volatile, so the zeroing of a buffer about to be freed is not optimized out.
            std::ptr::write_volatile(out.pbData.add(i), 0);
        }
        LocalFree(out.pbData.cast());
        v
    }
}

impl Wrap for Dpapi {
    fn protect(&self, plain: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32> {
        let (input, entropy) = (blob(plain), blob(entropy));
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: input blobs valid for the call; no description, no prompt struct.
        let ok = unsafe { CryptProtectData(&input, std::ptr::null(), &entropy, std::ptr::null(), std::ptr::null(), flags, &mut out) };
        if ok == 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(take(out))
    }

    fn unprotect(&self, wrapped: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32> {
        let (input, entropy) = (blob(wrapped), blob(entropy));
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in `protect`; no description is asked for.
        let ok = unsafe { CryptUnprotectData(&input, std::ptr::null_mut(), &entropy, std::ptr::null(), std::ptr::null(), flags, &mut out) };
        if ok == 0 {
            return Err(unsafe { GetLastError() });
        }
        Ok(take(out))
    }
}

/// Wraps a day key with `w`.
pub fn wrap_key(w: &dyn Wrap, key: &KeyBytes) -> Result<Vec<u8>> {
    w.protect(&key.0, ENTROPY, DPAPI_FLAGS).map_err(|code| anyhow!("CryptProtectData failed: error {code}"))
}

/// Unwraps a day key with `w`: the Windows error code if it will not.
pub fn unwrap_key(w: &dyn Wrap, wrapped: &[u8]) -> Result<KeyBytes, u32> {
    let mut plain = w.unprotect(wrapped, ENTROPY, DPAPI_FLAGS)?;
    let mut k = KeyBytes([0; KEY_LEN]);
    let fits = plain.len() == KEY_LEN;
    if fits {
        k.0.copy_from_slice(&plain);
    }
    // SAFETY: plain writes through valid references; volatile so they are not optimized out.
    plain.iter_mut().for_each(|b| unsafe { std::ptr::write_volatile(b, 0) });
    if !fits {
        return Err(13); // ERROR_INVALID_DATA
    }
    Ok(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID_A: &str = "0b6f2c1e-8d1a-4c3e-9f00-1234567890ab";
    const UUID_B: &str = "f47ac10b-58cc-4372-a567-0e02b2c3d479";

    fn key() -> KeyBytes {
        KeyBytes::random().unwrap()
    }

    #[test]
    fn a_seal_opens_to_what_was_sealed_and_two_seals_differ() {
        let k = key();
        for plain in [&b""[..], b"x", b"secret: hunter2 \x1b[1m", &vec![7u8; 200_000]] {
            let a = seal(&k, 3, Kind::Title, 1, UUID_A, plain).unwrap();
            assert_eq!(a.record.len(), NONCE_LEN + plain.len() + TAG_LEN);
            assert_eq!(open(&k, &a, Kind::Title, 1, UUID_A).unwrap(), plain);
            let b = seal(&k, 3, Kind::Title, 1, UUID_A, plain).unwrap();
            assert_ne!(a.record[..NONCE_LEN], b.record[..NONCE_LEN], "a nonce was reused");
            assert_ne!(a.record, b.record);
            if plain.len() >= 8 {
                assert!(!a.record.windows(8).any(|w| w == &plain[..8]), "the plaintext shows in the record");
            }
        }
    }

    #[test]
    fn a_changed_short_or_moved_record_is_damaged() {
        let k = key();
        let s = seal(&k, 3, Kind::Snapshot, 1, UUID_A, b"the last screen").unwrap();
        for at in [0, NONCE_LEN, NONCE_LEN + 4, s.record.len() - 1] {
            let mut flipped = s.clone();
            flipped.record[at] ^= 0x01;
            assert_eq!(open(&k, &flipped, Kind::Snapshot, 1, UUID_A), Err(OpenError::Damaged), "byte {at} flipped");
        }
        for len in [0, NONCE_LEN + TAG_LEN - 1, s.record.len() - 1] {
            let cut = Sealed { key_id: 3, record: s.record[..len].to_vec() };
            assert_eq!(open(&k, &cut, Kind::Snapshot, 1, UUID_A), Err(OpenError::Damaged), "cut to {len}");
        }
        assert_eq!(open(&k, &s, Kind::Snapshot, 1, UUID_B), Err(OpenError::Damaged), "moved to another session's row");
        assert_eq!(open(&k, &s, Kind::Title, 1, UUID_A), Err(OpenError::Damaged), "opened as another kind");
        assert_eq!(open(&k, &s, Kind::Snapshot, 2, UUID_A), Err(OpenError::Damaged), "opened as another format");
        let relabelled = Sealed { key_id: 4, ..s.clone() };
        assert_eq!(open(&k, &relabelled, Kind::Snapshot, 1, UUID_A), Err(OpenError::Damaged), "its key id changed");
        assert_eq!(open(&key(), &s, Kind::Snapshot, 1, UUID_A), Err(OpenError::Damaged), "another key");
        assert_eq!(open(&k, &s, Kind::Snapshot, 1, UUID_A).unwrap(), b"the last screen");
    }

    #[test]
    fn a_column_carries_its_key_id() {
        let k = key();
        let s = seal(&k, 0x0102_0304_0506, Kind::Cmdline, 1, UUID_A, b"claude").unwrap();
        let col = s.to_column();
        assert_eq!(col[0], 1);
        assert_eq!(Sealed::from_column(&col), Ok(s.clone()));
        assert_eq!(Sealed::from_column(&col[..9 + NONCE_LEN + TAG_LEN - 1]), Err(OpenError::Damaged));
        let mut other = col.clone();
        other[0] = 2;
        assert_eq!(Sealed::from_column(&other), Err(OpenError::Damaged), "an unknown column version");
        assert_eq!(Sealed::from_column(&[]), Err(OpenError::Damaged));
    }

    #[test]
    fn dpapi_wraps_and_unwraps_a_key_and_refuses_a_changed_one() {
        let k = key();
        let wrapped = wrap_key(&Dpapi, &k).unwrap();
        assert!(!wrapped.windows(KEY_LEN).any(|w| w == k.0), "the key shows in its wrapping");
        assert_eq!(unwrap_key(&Dpapi, &wrapped).map(|u| u.0).ok(), Some(k.0));
        let mut flipped = wrapped.clone();
        let mid = flipped.len() / 2;
        flipped[mid] ^= 0x01;
        assert_eq!(unwrap_key(&Dpapi, &flipped).err(), Some(13), "ERROR_INVALID_DATA");
        assert!(Dpapi.unprotect(&wrapped, b"another entropy", DPAPI_FLAGS).is_err(), "the entropy is part of the wrapping");
    }
}
