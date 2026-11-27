//! The phone companion's keys and paired devices in `state.db` (the plan's §2.2, Task 6; gate
//! PH12; migration 0014): sealed as the key store's are (`secrets.rs`): each row's secret part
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
use kaava_ipc::{BridgeDevice, DeviceInfo, SecretB64, Suite, phone_pair::MAX_DEVICES};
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
        DeviceInfo { id: self.id.clone(), name: self.name.clone(), suite: self.suite, paired_at: self.paired_at, last_seen: self.last_seen }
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

/// Removes device `id`; whether it was there. (`secure_delete` zeroes its pages.)
pub fn remove(db: &mut Db, id: &str) -> Result<bool> {
    Ok(db.conn().execute("DELETE FROM phone_devices WHERE id = ?1", [id])? == 1)
}

/// Device `id` connected at `at`.
pub fn seen(db: &mut Db, id: &str, at: u64) -> Result<bool> {
    Ok(db.conn().execute("UPDATE phone_devices SET last_seen = ?2 WHERE id = ?1", params![id, at as i64])? == 1)
}

/// Unpair all: every device and the PC's keys.
pub fn unpair_all(db: &mut Db) -> Result<()> {
    let tx = db.conn().transaction()?;
    tx.execute("DELETE FROM phone_devices", [])?;
    tx.execute("DELETE FROM phone_keys", [])?;
    tx.commit()?;
    Ok(())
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
