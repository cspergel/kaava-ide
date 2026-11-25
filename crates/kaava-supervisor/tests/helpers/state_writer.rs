//! `kaava-test-state-writer <state folder>`: commits two-row transactions of 1-200 KB through the
//! supervisor's own [`Store`], one after another, until it is killed (tests/state_crash.rs, gate
//! E5's first half). The two rows of a transaction must always agree: `crash_meta` holds the
//! sequence number, the length and a hash of the blob `crash_data` holds for the same slot. 32
//! slots are rewritten in turn, so the file stays small however long it runs.
use std::{
    io::Write,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use kaava_supervisor::state::Store;

/// The hash both rows must agree on (FNV-1a, 64-bit, as an i64 for SQLite).
pub fn hash(data: &[u8]) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h as i64
}

fn main() -> anyhow::Result<()> {
    let dir = std::env::args().nth(1).expect("usage: kaava-test-state-writer <state folder>");
    let store = Store::open(Path::new(&dir))?;
    store.exec(|db| {
        db.conn().execute_batch(
            "CREATE TABLE IF NOT EXISTS crash_meta (slot INTEGER PRIMARY KEY, seq INTEGER NOT NULL, len INTEGER NOT NULL, hash INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS crash_data (slot INTEGER PRIMARY KEY, seq INTEGER NOT NULL, data BLOB NOT NULL);",
        )?;
        Ok(())
    })?;
    let mut seq: i64 = store.exec(|db| Ok(db.conn().query_row("SELECT coalesce(max(seq), 0) FROM crash_meta", [], |r| r.get(0))?))?;
    let mut x = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64 | 1;
    let mut next = move || {
        // xorshift64
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    println!("ready");
    std::io::stdout().flush()?;
    loop {
        seq += 1;
        let len = 1024 + (next() % (199 * 1024)) as usize;
        let mut data = vec![0u8; len];
        for chunk in data.chunks_mut(8) {
            let v = next().to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
        let (slot, h) = (seq % 32, hash(&data));
        store.exec(move |db| {
            let tx = db.conn().transaction()?;
            tx.execute("INSERT OR REPLACE INTO crash_meta (slot, seq, len, hash) VALUES (?1, ?2, ?3, ?4)", (slot, seq, len as i64, h))?;
            tx.execute("INSERT OR REPLACE INTO crash_data (slot, seq, data) VALUES (?1, ?2, ?3)", (slot, seq, data))?;
            tx.commit()?;
            Ok(())
        })?;
    }
}
