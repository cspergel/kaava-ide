//! The phone companion's keys and paired devices in `state.db` (the plan's §2.2, Task 6; gate
//! PH12; migration 0015): sealed as the key store's are (`secrets.rs`): each row's secret part
//! wrapped by DPAPI on its own ([`Wrap`], CurrentUser, [`DPAPI_FLAGS`]: never a prompt), with an
//! entropy naming its row, so a wrapped value moved to another row does not open. Never under the
//! day keys (they expire; a paired phone must not).
//!
//! - **The PC's static keys** ([`keys`], [`set_keys`]): one private key per suite, made by the
//!   bridge and handed here to keep. Unpair all ([`unpair_all`]) deletes them with every device.
//! - **A device** ([`add`], [`list`], [`remove`]): its name, suite and public key wrapped; when it
//!   paired and last connected plain (times only). A row that won't unwrap (another Windows
//!   sign-in) is no device: it can't connect, and Unpair all clears it.

use anyhow::{Context, Result, anyhow, bail};
use kaava_ipc::{BridgeDevice, DeviceInfo, PushSubscription, SecretB64, Suite, phone_pair::MAX_DEVICES};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{
    Db,
    seal::{DPAPI_FLAGS, Wrap},
};
use crate::environment::zero_bytes;

/// A PC key's DPAPI entropy.
pub fn key_entropy(suite: Suite) -> Vec<u8> {
    format!("kaava-phone-key-v1:{}", suite.as_str()).into_bytes()
}

/// A device row's DPAPI entropy.
pub fn device_entropy(id: &str) -> Vec<u8> {
    format!("kaava-phone-device-v1:{id}").into_bytes()
}

/// What a device row wraps.
#[derive(Serialize, Deserialize)]
struct Sealed {
    name: String,
    suite: Suite,
    public: String,
}

/// A paired device, unwrapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub suite: Suite,
    /// base64url, as the bridge takes it.
    pub public: String,
    pub paired_at: u64,
    pub last_seen: Option<u64>,
}

impl Device {
    pub fn info(&self) -> DeviceInfo {
        DeviceInfo { id: self.id.clone(), name: self.name.clone(), suite: self.suite, paired_at: self.paired_at, last_seen: self.last_seen, push: None }
    }

    pub fn bridge(&self) -> BridgeDevice {
        BridgeDevice { id: self.id.clone(), name: self.name.clone(), suite: self.suite, public: self.public.clone() }
    }
}

/// The PC's keys, if both are stored and unwrap: `(x25519, p256)`.
pub fn keys(db: &mut Db, wrap: &dyn Wrap) -> Result<Option<(SecretB64, SecretB64)>> {
    let mut get = |suite: Suite| -> Result<Option<SecretB64>> {
        let wrapped: Option<Vec<u8>> = db.conn().query_row("SELECT wrapped FROM phone_keys WHERE suite = ?1", [suite.as_str()], |r| r.get(0)).optional()?;
        let Some(wrapped) = wrapped else { return Ok(None) };
        let Ok(mut plain) = wrap.unprotect(&wrapped, &key_entropy(suite), DPAPI_FLAGS) else { return Ok(None) };
        let text = String::from_utf8(plain.clone()).ok();
        zero_bytes(&mut plain);
        Ok(text.map(SecretB64))
    };
    match (get(Suite::X25519)?, get(Suite::P256)?) {
        (Some(x), Some(p)) => Ok(Some((x, p))),
        _ => Ok(None),
    }
}

/// Keeps the PC's keys (any earlier ones are replaced).
pub fn set_keys(db: &mut Db, wrap: &dyn Wrap, x25519: &SecretB64, p256: &SecretB64) -> Result<()> {
    let now = db.now_ms();
    let tx = db.conn().transaction()?;
    tx.execute("DELETE FROM phone_keys", [])?;
    for (suite, k) in [(Suite::X25519, x25519), (Suite::P256, p256)] {
        let wrapped = wrap.protect(k.0.as_bytes(), &key_entropy(suite), DPAPI_FLAGS).map_err(|c| anyhow!("CryptProtectData failed: error {c}"))?;
        tx.execute("INSERT INTO phone_keys (suite, wrapped, created_at) VALUES (?1, ?2, ?3)", params![suite.as_str(), wrapped, now])?;
    }
    tx.commit().context("keep the phone keys")?;
    Ok(())
}

/// Every device that unwraps, oldest first.
pub fn list(db: &mut Db, wrap: &dyn Wrap) -> Result<Vec<Device>> {
    let mut stmt = db.conn().prepare("SELECT id, wrapped, paired_at, last_seen FROM phone_devices ORDER BY paired_at, id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<i64>>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    let mut out = Vec::new();
    for (id, wrapped, paired_at, last_seen) in rows {
        let Ok(mut plain) = wrap.unprotect(&wrapped, &device_entropy(&id), DPAPI_FLAGS) else { continue };
        let sealed = serde_json::from_slice::<Sealed>(&plain);
        zero_bytes(&mut plain);
        if let Ok(s) = sealed {
            out.push(Device { id, name: s.name, suite: s.suite, public: s.public, paired_at: paired_at as u64, last_seen: last_seen.map(|t| t as u64) });
        }
    }
    Ok(out)
}

/// Keeps a newly paired device.
pub fn add(db: &mut Db, wrap: &dyn Wrap, d: &BridgeDevice) -> Result<Device> {
    if !kaava_ipc::phone_pair::id_ok(&d.id) || !kaava_ipc::phone_pair::name_ok(&d.name) {
        bail!("a device of another shape");
    }
    let now = db.now_ms();
    let count: i64 = db.conn().query_row("SELECT count(*) FROM phone_devices", [], |r| r.get(0))?;
    if count as usize >= MAX_DEVICES {
        bail!("too many devices (at most {MAX_DEVICES})");
    }
    let mut plain = serde_json::to_vec(&Sealed { name: d.name.clone(), suite: d.suite, public: d.public.clone() })?;
    let wrapped = wrap.protect(&plain, &device_entropy(&d.id), DPAPI_FLAGS).map_err(|c| anyhow!("CryptProtectData failed: error {c}"));
    zero_bytes(&mut plain);
    db.conn().execute("INSERT INTO phone_devices (id, wrapped, paired_at) VALUES (?1, ?2, ?3)", params![d.id, wrapped?, now]).context("keep a device")?;
    Ok(Device { id: d.id.clone(), name: d.name.clone(), suite: d.suite, public: d.public.clone(), paired_at: now as u64, last_seen: None })
}

/// How many devices are kept (whether or not they unwrap).
pub fn count(db: &mut Db) -> Result<usize> {
    Ok(db.conn().query_row("SELECT count(*) FROM phone_devices", [], |r| r.get::<_, i64>(0))? as usize)
}

/// Removes device `id` and its push subscription; whether it was there. (`secure_delete` zeroes
/// their pages.)
pub fn remove(db: &mut Db, id: &str) -> Result<bool> {
    let tx = db.conn().transaction()?;
    tx.execute("DELETE FROM phone_push WHERE device_id = ?1", [id])?;
    let gone = tx.execute("DELETE FROM phone_devices WHERE id = ?1", [id])? == 1;
    let mut skip = skip_of(&tx)?;
    if skip.remove(id) {
        put_skip(&tx, &skip)?;
    }
    tx.commit()?;
    Ok(gone)
}

/// Device `id` connected at `at`.
pub fn seen(db: &mut Db, id: &str, at: u64) -> Result<bool> {
    Ok(db.conn().execute("UPDATE phone_devices SET last_seen = ?2 WHERE id = ?1", params![id, at as i64])? == 1)
}

/// Unpair all: every device, every push subscription, and the PC's keys (the VAPID key too).
pub fn unpair_all(db: &mut Db) -> Result<()> {
    let tx = db.conn().transaction()?;
    tx.execute("DELETE FROM phone_push", [])?;
    tx.execute("DELETE FROM settings WHERE key = ?1", [SKIP_LINKED])?;
    tx.execute("DELETE FROM phone_vapid", [])?;
    tx.execute("DELETE FROM phone_devices", [])?;
    tx.execute("DELETE FROM phone_keys", [])?;
    tx.commit()?;
    Ok(())
}

// ---- Web Push (Task 10) ----

/// A push subscription row's DPAPI entropy.
pub fn push_entropy(device_id: &str) -> Vec<u8> {
    format!("kaava-phone-push-v1:{device_id}").into_bytes()
}

/// The VAPID key's DPAPI entropy.
pub const VAPID_ENTROPY: &[u8] = b"kaava-phone-vapid-v1";

/// Every push subscription that unwraps, of a device that is still paired: `(device id, its
/// subscription, since)`.
pub fn push_list(db: &mut Db, wrap: &dyn Wrap) -> Result<Vec<(String, PushSubscription, u64)>> {
    let mut stmt = db.conn().prepare("SELECT p.device_id, p.wrapped, p.since FROM phone_push p JOIN phone_devices d ON d.id = p.device_id ORDER BY p.since, p.device_id")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, i64>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    let mut out = Vec::new();
    for (id, wrapped, since) in rows {
        let Ok(mut plain) = wrap.unprotect(&wrapped, &push_entropy(&id), DPAPI_FLAGS) else { continue };
        let sub = serde_json::from_slice::<PushSubscription>(&plain);
        zero_bytes(&mut plain);
        if let Ok(sub) = sub {
            out.push((id, sub, since as u64));
        }
    }
    Ok(out)
}

/// Keeps `sub` for paired device `device_id` (an earlier one is replaced); since when. `None`: no
/// such device.
pub fn push_set(db: &mut Db, wrap: &dyn Wrap, device_id: &str, sub: &PushSubscription) -> Result<Option<u64>> {
    let paired: Option<i64> = db.conn().query_row("SELECT 1 FROM phone_devices WHERE id = ?1", [device_id], |r| r.get(0)).optional()?;
    if paired.is_none() {
        return Ok(None);
    }
    let now = db.now_ms();
    let mut plain = serde_json::to_vec(sub)?;
    let wrapped = wrap.protect(&plain, &push_entropy(device_id), DPAPI_FLAGS).map_err(|c| anyhow!("CryptProtectData failed: error {c}"));
    zero_bytes(&mut plain);
    db.conn().execute("INSERT OR REPLACE INTO phone_push (device_id, wrapped, since) VALUES (?1, ?2, ?3)", params![device_id, wrapped?, now]).context("keep a push subscription")?;
    Ok(Some(now as u64))
}

/// Whether device `id` is paired now.
pub fn paired(db: &mut Db, id: &str) -> Result<bool> {
    Ok(db.conn().query_row("SELECT count(*) FROM phone_devices WHERE id = ?1", [id], |r| r.get::<_, i64>(0))? == 1)
}

/// Deletes device `device_id`'s push subscription; whether it had one.
pub fn push_remove(db: &mut Db, device_id: &str) -> Result<bool> {
    Ok(db.conn().execute("DELETE FROM phone_push WHERE device_id = ?1", [device_id])? == 1)
}

/// The supervisor's own setting (off the clients' allow-list, not in `load_state`'s): the paired
/// devices whose skip switch is on ([`kaava_ipc::PushOp::SkipLinked`]), a JSON list of ids. Ids
/// only: nothing secret. Revoke and Unpair all take a device off it.
const SKIP_LINKED: &str = "phone_push_skip_linked";

fn skip_of(c: &rusqlite::Connection) -> Result<std::collections::BTreeSet<String>> {
    let raw: Option<String> = c.query_row("SELECT value FROM settings WHERE key = ?1", [SKIP_LINKED], |r| r.get(0)).optional()?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
}

fn put_skip(c: &rusqlite::Connection, skip: &std::collections::BTreeSet<String>) -> Result<()> {
    if skip.is_empty() {
        c.execute("DELETE FROM settings WHERE key = ?1", [SKIP_LINKED])?;
    } else {
        c.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![SKIP_LINKED, serde_json::to_string(skip)?]).context("keep the skip switch")?;
    }
    Ok(())
}

/// The paired devices whose skip switch is on.
pub fn skip_linked(db: &mut Db) -> Result<std::collections::BTreeSet<String>> {
    let mut skip = skip_of(db.conn())?;
    let mut paired_now = std::collections::BTreeSet::new();
    for id in &skip {
        if paired(db, id)? {
            paired_now.insert(id.clone());
        }
    }
    skip.retain(|id| paired_now.contains(id));
    Ok(skip)
}

/// Sets paired device `device_id`'s skip switch; `false`: no such device (nothing kept).
pub fn set_skip_linked(db: &mut Db, device_id: &str, on: bool) -> Result<bool> {
    if !paired(db, device_id)? {
        return Ok(false);
    }
    let tx = db.conn().transaction()?;
    let mut skip = skip_of(&tx)?;
    let changed = if on { skip.insert(device_id.to_owned()) } else { skip.remove(device_id) };
    if changed {
        put_skip(&tx, &skip)?;
    }
    tx.commit()?;
    Ok(true)
}

/// The PC's VAPID private key (32 bytes), made and kept at the first ask.
pub fn vapid(db: &mut Db, wrap: &dyn Wrap) -> Result<Vec<u8>> {
    let wrapped: Option<Vec<u8>> = db.conn().query_row("SELECT wrapped FROM phone_vapid WHERE id = 1", [], |r| r.get(0)).optional()?;
    if let Some(w) = wrapped
        && let Ok(plain) = wrap.unprotect(&w, VAPID_ENTROPY, DPAPI_FLAGS)
    {
        return Ok(plain);
    }
    let (mut secret, _) = crate::notify::webpush::Vapid::generate()?;
    let now = db.now_ms();
    let kept = match wrap.protect(&secret, VAPID_ENTROPY, DPAPI_FLAGS) {
        Ok(w) => db.conn().execute("INSERT OR REPLACE INTO phone_vapid (id, wrapped, created_at) VALUES (1, ?1, ?2)", params![w, now]).map(|_| ()).map_err(anyhow::Error::from),
        Err(c) => Err(anyhow!("CryptProtectData failed: error {c}")),
    };
    if let Err(e) = kept {
        zero_bytes(&mut secret);
        return Err(e);
    }
    Ok(secret)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::state::seal::Dpapi;

    const PUBLIC: &str = "cHVibGljLWtleS1NQVJLRVItMDEyMzQ1Njc4OWFiY2RlZg";
    const KEY: &str = "cHJpdmF0ZS1rZXktTUFSS0VSLTAxMjM0NTY3ODlhYmNkZWY";

    fn open() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (db, _) = Db::open(dir.path(), Arc::new(|| 1_764_000_000_000)).unwrap();
        (dir, db)
    }

    fn device(id: &str) -> BridgeDevice {
        BridgeDevice { id: id.into(), name: "iPhone MARKER-NAME".into(), suite: Suite::X25519, public: PUBLIC.into() }
    }

    #[test]
    fn keys_and_devices_round_trip_and_are_never_plain_on_disk() {
        let (dir, mut db) = open();
        assert_eq!(keys(&mut db, &Dpapi).unwrap(), None);
        set_keys(&mut db, &Dpapi, &SecretB64(KEY.into()), &SecretB64("cDI1Ng".into())).unwrap();
        assert_eq!(keys(&mut db, &Dpapi).unwrap(), Some((SecretB64(KEY.into()), SecretB64("cDI1Ng".into()))));
        let d = add(&mut db, &Dpapi, &device("ph-1")).unwrap();
        assert_eq!(list(&mut db, &Dpapi).unwrap(), std::slice::from_ref(&d));
        assert!(seen(&mut db, "ph-1", 1_764_000_100_000).unwrap());
        assert_eq!(list(&mut db, &Dpapi).unwrap()[0].last_seen, Some(1_764_000_100_000));
        db.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        for f in ["state.db", "state.db-wal"] {
            let bytes = std::fs::read(dir.path().join(f)).unwrap_or_default();
            for marker in [KEY, PUBLIC, "MARKER-NAME"] {
                assert!(!bytes.windows(marker.len()).any(|w| w == marker.as_bytes()), "{marker} is plain in {f}");
            }
        }
    }

    #[test]
    fn a_row_moved_to_another_id_does_not_open_and_revoke_and_unpair_all_delete() {
        let (_d, mut db) = open();
        add(&mut db, &Dpapi, &device("ph-1")).unwrap();
        add(&mut db, &Dpapi, &device("ph-2")).unwrap();
        db.conn().execute("UPDATE phone_devices SET wrapped = (SELECT wrapped FROM phone_devices WHERE id = 'ph-1') WHERE id = 'ph-2'", []).unwrap();
        assert_eq!(list(&mut db, &Dpapi).unwrap().iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["ph-1"], "ph-1's wrapping opened as ph-2's");
        assert!(remove(&mut db, "ph-1").unwrap());
        assert!(!remove(&mut db, "ph-1").unwrap());
        set_keys(&mut db, &Dpapi, &SecretB64(KEY.into()), &SecretB64(KEY.into())).unwrap();
        unpair_all(&mut db).unwrap();
        assert_eq!((count(&mut db).unwrap(), keys(&mut db, &Dpapi).unwrap()), (0, None));
    }

    #[test]
    fn the_skip_switch_is_off_by_default_kept_per_paired_device_and_goes_with_it() {
        let (_d, mut db) = open();
        assert!(!set_skip_linked(&mut db, "ph-1", true).unwrap(), "no such device: nothing kept");
        add(&mut db, &Dpapi, &device("ph-1")).unwrap();
        add(&mut db, &Dpapi, &device("ph-2")).unwrap();
        assert!(skip_linked(&mut db).unwrap().is_empty(), "off by default");
        assert!(set_skip_linked(&mut db, "ph-1", true).unwrap());
        assert!(set_skip_linked(&mut db, "ph-2", true).unwrap());
        assert!(set_skip_linked(&mut db, "ph-2", false).unwrap());
        assert_eq!(skip_linked(&mut db).unwrap().into_iter().collect::<Vec<_>>(), ["ph-1"]);
        assert!(remove(&mut db, "ph-1").unwrap());
        assert!(skip_linked(&mut db).unwrap().is_empty(), "revoke takes it");
        set_skip_linked(&mut db, "ph-2", true).unwrap();
        unpair_all(&mut db).unwrap();
        assert_eq!(db.conn().query_row("SELECT count(*) FROM settings WHERE key = ?1", [SKIP_LINKED], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn a_push_subscription_is_sealed_kept_only_for_a_paired_device_and_goes_with_it() {
        let (dir, mut db) = open();
        let sub = PushSubscription { endpoint: "https://web.push.apple.com/MARKER-ENDPOINT".into(), p256dh: "MARKER-P256DH".into(), auth: "MARKER-AUTH".into() };
        assert_eq!(push_set(&mut db, &Dpapi, "ph-1", &sub).unwrap(), None, "no such device: nothing kept");
        add(&mut db, &Dpapi, &device("ph-1")).unwrap();
        add(&mut db, &Dpapi, &device("ph-2")).unwrap();
        assert!(push_set(&mut db, &Dpapi, "ph-1", &sub).unwrap().is_some());
        assert!(push_set(&mut db, &Dpapi, "ph-2", &sub).unwrap().is_some());
        assert_eq!(push_list(&mut db, &Dpapi).unwrap().iter().map(|(id, s, _)| (id.as_str(), s == &sub)).collect::<Vec<_>>(), [("ph-1", true), ("ph-2", true)]);
        let key = vapid(&mut db, &Dpapi).unwrap();
        assert_eq!(key.len(), 32);
        assert_eq!(vapid(&mut db, &Dpapi).unwrap(), key, "made once, then kept");
        // A row moved to another device does not open.
        db.conn().execute("UPDATE phone_push SET wrapped = (SELECT wrapped FROM phone_push WHERE device_id = 'ph-1') WHERE device_id = 'ph-2'", []).unwrap();
        assert_eq!(push_list(&mut db, &Dpapi).unwrap().len(), 1);
        db.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        for f in ["state.db", "state.db-wal"] {
            let bytes = std::fs::read(dir.path().join(f)).unwrap_or_default();
            for marker in [b"MARKER-ENDPOINT".as_slice(), b"MARKER-P256DH", b"MARKER-AUTH", &key] {
                assert!(!bytes.windows(marker.len()).any(|w| w == marker), "plain in {f}");
            }
        }
        // Revoke takes the device's subscription with it; Unpair all every one, and the VAPID key.
        assert!(remove(&mut db, "ph-1").unwrap());
        assert_eq!(db.conn().query_row("SELECT count(*) FROM phone_push WHERE device_id = 'ph-1'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        push_set(&mut db, &Dpapi, "ph-2", &sub).unwrap();
        assert!(push_remove(&mut db, "ph-2").unwrap());
        assert!(!push_remove(&mut db, "ph-2").unwrap());
        push_set(&mut db, &Dpapi, "ph-2", &sub).unwrap();
        unpair_all(&mut db).unwrap();
        assert_eq!(db.conn().query_row("SELECT (SELECT count(*) FROM phone_push) + (SELECT count(*) FROM phone_vapid)", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_ne!(vapid(&mut db, &Dpapi).unwrap(), key, "a new VAPID key after Unpair all");
    }

    #[test]
    fn devices_are_checked_and_bounded() {
        let (_d, mut db) = open();
        assert!(add(&mut db, &Dpapi, &BridgeDevice { id: "a b".into(), ..device("x") }).is_err());
        assert!(add(&mut db, &Dpapi, &BridgeDevice { name: "a\nb".into(), ..device("ph-0") }).is_err());
        for n in 0..MAX_DEVICES {
            add(&mut db, &Dpapi, &device(&format!("ph-{n}"))).unwrap();
        }
        assert!(add(&mut db, &Dpapi, &device("ph-extra")).is_err());
    }
}
