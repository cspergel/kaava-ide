//! The key store (the adapters plan, §2.5; Task B2; AP9, AP10): API keys for launch profiles, each
//! wrapped by DPAPI on its own, beside `seal.rs` and `keys.rs` and with their [`Wrap`] and flags
//! (CurrentUser, [`DPAPI_FLAGS`]: never a prompt). The entropy is `kaava-secret-v1:<id>`, so a
//! wrapped key moved to another row does not open. Keys never expire (the day keys do: P3).
//!
//! - **Write-only from the UI:** [`set`] takes a value once and answers [`SecretInfo`]; nothing
//!   here or in the protocol hands a value back to a client. To change a key, it is set again.
//! - **Unwrapped only at a spawn** ([`unseal`]), into that spawn's environment, and into the
//!   redactor while its tab runs (`state::redact`). Nothing is cached between spawns: an unwrap is
//!   about 0.2 ms.
//!
//! What it protects against, and what not (the persistence research §4.1's terms): other Windows
//! users, a disk or backup read without the user's password, grep over the user's files, and
//! Kaava's own stores. **Not** a program running as the user (it can call DPAPI, or read a tab's
//! environment from its process), the agent printing its environment into its own transcript, or a
//! leak on the provider's side.

use anyhow::{Context, Result, bail};
use kaava_ipc::{
    SecretInfo,
    profiles::{MAX_NAME_BYTES, MAX_SECRET_BYTES, MAX_SECRETS},
};
use rusqlite::{OptionalExtension, params};

use super::{
    Db,
    seal::{DPAPI_FLAGS, Wrap},
};
use crate::environment::{SecretValue, UnsealError, zero_bytes};

/// A key's DPAPI entropy: `kaava-secret-v1:<id>`.
pub fn entropy(id: i64) -> Vec<u8> {
    format!("kaava-secret-v1:{id}").into_bytes()
}

/// Checks a key's name and value before it is stored: the reason, which never quotes the value.
pub fn check(name: &str, value: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() || name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
        return Err(format!("a key needs a name of 1 to {MAX_NAME_BYTES} characters"));
    }
    if value.is_empty() || value.len() > MAX_SECRET_BYTES || value.contains('\0') {
        return Err(format!("a key's value is 1 to {MAX_SECRET_BYTES} bytes, with no NUL"));
    }
    Ok(())
}

/// Stores a new key named `name`, wrapped by `wrap`: its info (never its value).
pub fn set(db: &mut Db, wrap: &dyn Wrap, name: &str, value: &str) -> Result<SecretInfo> {
    if let Err(why) = check(name, value) {
        bail!(why);
    }
    let now = db.now_ms();
    let name = name.trim().to_owned();
    let tx = db.conn().transaction()?;
    let count: i64 = tx.query_row("SELECT count(*) FROM secrets", [], |r| r.get(0))?;
    if count as usize >= MAX_SECRETS {
        bail!("too many keys (at most {MAX_SECRETS})");
    }
    // The row first, for its id: the entropy names it.
    tx.execute("INSERT INTO secrets (name, wrapped, set_at) VALUES (?1, x'', ?2)", params![name, now]).context("store a key")?;
    let id = tx.last_insert_rowid();
    let wrapped = wrap.protect(value.as_bytes(), &entropy(id), DPAPI_FLAGS).map_err(|code| anyhow::anyhow!("CryptProtectData failed: error {code}"))?;
    tx.execute("UPDATE secrets SET wrapped = ?2 WHERE id = ?1", params![id, wrapped])?;
    tx.commit().context("store a key")?;
    Ok(SecretInfo { id, name, set_at: now as u64, used_at: None })
}

/// Deletes key `id`. Whether it existed. (`secure_delete` zeroes its row's pages.)
pub fn delete(db: &mut Db, id: i64) -> Result<bool> {
    Ok(db.conn().execute("DELETE FROM secrets WHERE id = ?1", [id])? == 1)
}

/// Every key's info, by id.
pub fn list(db: &mut Db) -> Result<Vec<SecretInfo>> {
    let mut stmt = db.conn().prepare("SELECT id, name, set_at, used_at FROM secrets ORDER BY id")?;
    let rows = stmt.query_map([], |r| Ok(SecretInfo { id: r.get(0)?, name: r.get(1)?, set_at: r.get::<_, i64>(2)? as u64, used_at: r.get::<_, Option<i64>>(3)?.map(|t| t as u64) }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether key `id` is in the store.
pub fn exists(db: &mut Db, id: i64) -> Result<bool> {
    Ok(db.conn().query_row("SELECT 1 FROM secrets WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some())
}

/// Key `id`'s value, unwrapped by `wrap` for a spawn, and its `used_at` set: missing if it is not
/// in the store, unreadable if DPAPI will not unwrap it (another Windows sign-in, a reset
/// password) or it is not text. DPAPI's own buffer is zeroed (`seal::take`), and so is the copy
/// here once it is a [`SecretValue`].
pub fn unseal(db: &mut Db, wrap: &dyn Wrap, id: i64) -> Result<SecretValue, UnsealError> {
    let wrapped: Option<Vec<u8>> = db.conn().query_row("SELECT wrapped FROM secrets WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(|_| UnsealError::Missing)?;
    let wrapped = wrapped.ok_or(UnsealError::Missing)?;
    let mut plain = wrap.unprotect(&wrapped, &entropy(id), DPAPI_FLAGS).map_err(|_| UnsealError::Unreadable)?;
    let value = match std::str::from_utf8(&plain) {
        Ok(s) => SecretValue::new(s.to_owned()),
        Err(_) => {
            zero_bytes(&mut plain);
            return Err(UnsealError::Unreadable);
        }
    };
    zero_bytes(&mut plain);
    let now = db.now_ms();
    let _ = db.conn().execute("UPDATE secrets SET used_at = ?2 WHERE id = ?1", params![id, now]);
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    use super::*;
    use crate::state::seal::Dpapi;

    /// A `Wrap` that records every call's entropy and flags, and can refuse to unwrap (another
    /// Windows sign-in). Its "wrapping" is the plain bytes reversed with the entropy appended, so a
    /// test can see that the store never keeps the value as it is.
    #[derive(Default)]
    struct Counting {
        calls: Mutex<Vec<(&'static str, Vec<u8>, u32)>>,
        refuse: AtomicBool,
    }

    impl Wrap for Counting {
        fn protect(&self, plain: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32> {
            self.calls.lock().unwrap().push(("protect", entropy.to_vec(), flags));
            let mut w: Vec<u8> = plain.iter().rev().copied().collect();
            w.extend_from_slice(entropy);
            Ok(w)
        }

        fn unprotect(&self, wrapped: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>, u32> {
            self.calls.lock().unwrap().push(("unprotect", entropy.to_vec(), flags));
            if self.refuse.load(Ordering::SeqCst) {
                return Err(0x8009_000B); // NTE_BAD_KEY_STATE: another sign-in
            }
            let body = wrapped.strip_suffix(entropy).ok_or(13u32)?;
            Ok(body.iter().rev().copied().collect())
        }
    }

    fn open() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), Arc::new(|| 1_764_000_000_000)).unwrap();
        (dir, db)
    }

    const MARKER: &str = "sk-kaava-MARKER-0123456789";

    #[test]
    fn a_key_is_wrapped_on_its_own_with_its_id_in_the_entropy_and_never_a_prompt() {
        let (_d, mut db) = open();
        let w = Counting::default();
        let a = set(&mut db, &w, " OpenRouter key ", MARKER).unwrap();
        let b = set(&mut db, &w, "DeepSeek key", "another-value-12345").unwrap();
        assert_eq!((a.name.as_str(), a.used_at), ("OpenRouter key", None));
        assert_ne!(a.id, b.id);
        let calls = w.calls.lock().unwrap().clone();
        assert_eq!(calls, vec![("protect", entropy(a.id), DPAPI_FLAGS), ("protect", entropy(b.id), DPAPI_FLAGS)]);
        assert_eq!(DPAPI_FLAGS, windows_sys::Win32::Security::Cryptography::CRYPTPROTECT_UI_FORBIDDEN, "exactly UI_FORBIDDEN: CurrentUser scope, never a prompt");
        assert_eq!(entropy(a.id), format!("kaava-secret-v1:{}", a.id).into_bytes());
        assert_eq!(unseal(&mut db, &w, a.id).unwrap().as_str(), MARKER);
        assert_eq!(unseal(&mut db, &w, b.id).unwrap().as_str(), "another-value-12345");
        assert_eq!(list(&mut db).unwrap().iter().map(|i| (i.id, i.used_at.is_some())).collect::<Vec<_>>(), vec![(a.id, true), (b.id, true)], "used_at set at a spawn");
    }

    #[test]
    fn a_wrapped_key_moved_to_another_id_does_not_open() {
        let (_d, mut db) = open();
        let a = set(&mut db, &Dpapi, "a", MARKER).unwrap();
        let b = set(&mut db, &Dpapi, "b", "the-second-key-value").unwrap();
        assert_eq!(unseal(&mut db, &Dpapi, a.id).unwrap().as_str(), MARKER, "real DPAPI round trip");
        db.conn().execute("UPDATE secrets SET wrapped = (SELECT wrapped FROM secrets WHERE id = ?1) WHERE id = ?2", [a.id, b.id]).unwrap();
        assert_eq!(unseal(&mut db, &Dpapi, b.id).err(), Some(UnsealError::Unreadable), "a's wrapping opened as b's");
        assert_eq!(unseal(&mut db, &Dpapi, 999).err(), Some(UnsealError::Missing));
    }

    #[test]
    fn another_sign_in_reads_the_key_as_unreadable_and_a_deleted_one_as_missing() {
        let (_d, mut db) = open();
        let w = Counting::default();
        let a = set(&mut db, &w, "a", MARKER).unwrap();
        w.refuse.store(true, Ordering::SeqCst);
        assert_eq!(unseal(&mut db, &w, a.id).err(), Some(UnsealError::Unreadable));
        assert!(exists(&mut db, a.id).unwrap());
        assert!(delete(&mut db, a.id).unwrap());
        assert!(!exists(&mut db, a.id).unwrap());
        assert_eq!(unseal(&mut db, &w, a.id).err(), Some(UnsealError::Missing));
        assert!(!delete(&mut db, a.id).unwrap());
    }

    #[test]
    fn the_value_is_never_kept_plain_and_ids_are_never_reused() {
        let (dir, mut db) = open();
        let a = set(&mut db, &Dpapi, "a", MARKER).unwrap();
        delete(&mut db, a.id).unwrap();
        let b = set(&mut db, &Dpapi, "b", MARKER).unwrap();
        assert!(b.id > a.id, "a deleted key's id came back: a profile naming it would get another key");
        db.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        for f in ["state.db", "state.db-wal"] {
            let bytes = std::fs::read(dir.path().join(f)).unwrap_or_default();
            let utf16: Vec<u8> = MARKER.encode_utf16().flat_map(u16::to_le_bytes).collect();
            for (form, needle) in [("UTF-8", MARKER.as_bytes()), ("UTF-16LE", &utf16[..])] {
                assert!(!bytes.windows(needle.len()).any(|w| w == needle), "the key is in {f} as {form}");
            }
        }
    }

    /// A key outlives a relaunch and the day keys' expiry (P3 is for screens, not keys).
    #[test]
    fn a_key_survives_a_relaunch_and_a_day_key_expiry() {
        use std::sync::atomic::AtomicI64;
        let t0 = 1_764_000_000_000i64;
        let at = Arc::new(AtomicI64::new(t0));
        let read = Arc::clone(&at);
        let clock: crate::state::Clock = Arc::new(move || read.load(Ordering::SeqCst));
        let dir = tempfile::tempdir().unwrap();
        let id = {
            let (mut db, _) = Db::open(dir.path(), Arc::clone(&clock)).unwrap();
            db.seal(crate::state::Kind::Title, 1, "x", b"a day key is made").unwrap();
            set(&mut db, &Dpapi, "a", MARKER).unwrap().id
        };
        at.store(t0 + 30 * crate::state::expiry::DAY_MS, Ordering::SeqCst);
        let (mut db, _) = Db::open(dir.path(), clock).unwrap();
        crate::state::expiry::run(&mut db).unwrap();
        let day_keys: i64 = db.conn().query_row("SELECT count(*) FROM keys WHERE created_at = ?1", [t0], |r| r.get(0)).unwrap();
        assert_eq!(day_keys, 0, "the old day key expired");
        let wrap = db.wrap().unwrap();
        assert_eq!(unseal(&mut db, &*wrap, id).unwrap().as_str(), MARKER, "the key went with the day keys");
    }

    #[test]
    fn names_and_values_are_checked_and_the_store_is_bounded() {
        let (_d, mut db) = open();
        let w = Counting::default();
        for (name, value) in [("", "v"), ("a\nb", "v"), (&"n".repeat(129)[..], "v"), ("n", ""), ("n", "a\0b"), ("n", &"v".repeat(4097)[..])] {
            let err = set(&mut db, &w, name, value).unwrap_err().to_string();
            assert!(!value.is_empty() && !err.contains(value) || value.is_empty(), "the refusal quotes the value: {err}");
        }
        assert!(set(&mut db, &w, &"n".repeat(128), &"v".repeat(4096)).is_ok(), "the limits themselves are allowed");
        for i in 1..MAX_SECRETS {
            set(&mut db, &w, &format!("k{i}"), "value").unwrap();
        }
        assert!(set(&mut db, &w, "one too many", "value").is_err());
        assert!(w.calls.lock().unwrap().len() == MAX_SECRETS, "a refused key was wrapped");
    }
}
