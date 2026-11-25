//! Gate E8 (Phase 1 plan, Task 9): no secret in the clear. A marker printed by a session, set as
//! its title and on its command line is in none of `state.db`, its `-wal` and its `-shm`, as UTF-8
//! or UTF-16LE. After Clear this tab, Clear all and expiry, not one 32-byte piece of the cleared
//! ciphertexts is left either; Clear all leaves one new key. Saving off writes nothing, and deletes
//! the screen saved before at once.
mod common;

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use kaava_ipc::Program;
use kaava_supervisor::{
    pty::SpawnSpec,
    session::SessionManager,
    state::{Clock, Store, expiry},
};

const MARKER: &str = "kaava-secret-7f3a9c";

fn cmd(script: &str) -> SpawnSpec {
    SpawnSpec { program: "cmd.exe".into(), args: vec!["/c".into(), script.into()], cwd: std::env::temp_dir(), cols: 100, rows: 30, env: None, restored: None }
}

/// A clock the test can move forward.
fn clock() -> (Clock, Arc<AtomicI64>) {
    let at = Arc::new(AtomicI64::new(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64));
    let read = Arc::clone(&at);
    (Arc::new(move || read.load(Ordering::SeqCst)), at)
}

fn manager(dir: &Path, c: Clock) -> (SessionManager, Arc<Store>) {
    common::bundled_conpty();
    let store = Arc::new(Store::open_with(dir, c).unwrap());
    (SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap(), store)
}

/// Every file of the database, as it is on disk now.
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    ["state.db", "state.db-wal", "state.db-shm"].iter().filter_map(|n| std::fs::read(dir.join(n)).ok().map(|b| (n.to_string(), b))).collect()
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// No file holds the marker, as UTF-8 or as UTF-16LE.
fn assert_no_marker(dir: &Path, when: &str) {
    for (name, bytes) in files(dir) {
        for needle in [MARKER.as_bytes().to_vec(), utf16(MARKER)] {
            assert!(memchr::memmem::find(&bytes, &needle).is_none(), "{when}: the marker is in {name} in the clear");
        }
    }
}

/// No file holds any 32-byte piece of `blob` (taken every 32 bytes).
fn assert_none_of(dir: &Path, blob: &[u8], when: &str) {
    assert!(blob.len() >= 64, "{when}: nothing to look for");
    for (name, bytes) in files(dir) {
        for piece in blob.as_chunks::<32>().0 {
            assert!(memchr::memmem::find(&bytes, piece).is_none(), "{when}: a piece of the cleared ciphertext is still in {name}");
        }
    }
}

fn wait(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

/// A session that prints the marker, sets it as its title and has it on its command line, its
/// screen saved (flushed). Returns its id and key.
fn secret_session(m: &SessionManager) -> (u32, String) {
    secret_session_then(m, "ping -n 30 127.0.0.1 >nul")
}

/// As [`secret_session`], the session going on with `then`.
fn secret_session_then(m: &SessionManager, then: &str) -> (u32, String) {
    let info = m.spawn(Program::Shell, cmd(&format!("title {MARKER}& echo {MARKER}& {then}"))).unwrap();
    assert!(wait(Duration::from_secs(20), || m.raw_scrollback(info.session_id).is_some_and(|b| String::from_utf8_lossy(&b).contains(MARKER))));
    assert!(m.flush().unwrap() >= 1);
    (info.session_id, info.key.unwrap())
}

fn sealed_of(store: &Store, key: &str) -> (Vec<u8>, Vec<u8>) {
    let key = key.to_owned();
    store
        .exec(move |db| {
            let snap: Vec<u8> = db.conn().query_row("SELECT data FROM snapshots WHERE session_uuid = ?1", [&key], |r| r.get(0))?;
            let cmdline: Vec<u8> = db.conn().query_row("SELECT cmdline_sealed FROM sessions WHERE uuid = ?1", [&key], |r| r.get(0))?;
            Ok((snap, cmdline))
        })
        .unwrap()
}

#[test]
fn nothing_is_in_the_clear_and_a_cleared_tab_leaves_no_piece_of_its_ciphertext() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _) = clock();
    let (m, store) = manager(dir.path(), c);
    let (id, key) = secret_session(&m);
    let (snap, cmdline) = sealed_of(&store, &key);
    assert_no_marker(dir.path(), "saved");
    m.clear_saved(Some(id)).unwrap();
    assert_no_marker(dir.path(), "after Clear this tab");
    assert_none_of(dir.path(), &snap, "after Clear this tab");
    // Its command line is not the tab's screen: it stays (sealed) until Clear all.
    m.clear_saved(None).unwrap();
    assert_none_of(dir.path(), &cmdline, "after Clear all");
    let keys: i64 = store.exec(|db| Ok(db.conn().query_row("SELECT count(*) FROM keys", [], |r| r.get(0))?)).unwrap();
    assert_eq!(keys, 1, "Clear all leaves one new key");
    m.kill_all();
}

#[test]
fn clear_all_takes_every_screen_and_command_line_and_every_old_key() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _) = clock();
    let (m, store) = manager(dir.path(), c);
    let (_, a) = secret_session(&m);
    let (_, b) = secret_session(&m);
    let sealed: Vec<(Vec<u8>, Vec<u8>)> = [&a, &b].iter().map(|k| sealed_of(&store, k)).collect();
    let old_keys: Vec<i64> = store.exec(|db| Ok(db.conn().prepare("SELECT id FROM keys")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)).unwrap();
    m.clear_saved(None).unwrap();
    for (snap, cmdline) in &sealed {
        assert_none_of(dir.path(), snap, "after Clear all");
        assert_none_of(dir.path(), cmdline, "after Clear all");
    }
    let keys: Vec<i64> = store.exec(|db| Ok(db.conn().prepare("SELECT id FROM keys")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)).unwrap();
    assert_eq!(keys.len(), 1);
    assert!(!old_keys.contains(&keys[0]), "an old key was kept");
    let left: (i64, i64) = store.exec(|db| Ok(db.conn().query_row("SELECT (SELECT count(*) FROM snapshots), (SELECT count(*) FROM sessions WHERE cmdline_sealed IS NOT NULL)", [], |r| Ok((r.get(0)?, r.get(1)?)))?)).unwrap();
    assert_eq!(left, (0, 0));
    m.kill_all();
}

#[test]
fn expiry_leaves_no_piece_of_an_ended_sessions_ciphertext() {
    let dir = tempfile::tempdir().unwrap();
    let (c, at) = clock();
    let (m, store) = manager(dir.path(), c);
    let (id, key) = secret_session(&m);
    let (snap, cmdline) = sealed_of(&store, &key);
    m.kill(id).unwrap();
    assert!(wait(Duration::from_secs(20), || !m.is_alive(id)));
    store.exec(|_| Ok(())).unwrap();
    at.fetch_add(8 * 24 * 3600 * 1000 + 3600 * 1000, Ordering::SeqCst);
    let expired = store.exec(expiry::run).unwrap();
    assert_eq!((expired.sessions, expired.keys), (1, 1), "{expired:?}");
    assert_none_of(dir.path(), &snap, "after expiry");
    assert_none_of(dir.path(), &cmdline, "after expiry");
    assert_no_marker(dir.path(), "after expiry");
}

#[test]
fn saving_off_deletes_the_saved_screen_at_once_and_saves_nothing_more() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _) = clock();
    let (m, store) = manager(dir.path(), c);
    // It goes on writing, a line a second: dirty all along.
    let (id, key) = secret_session_then(&m, "for /l %i in (1,1,40) do @(echo line %i& ping -n 2 127.0.0.1 >nul)");
    let (snap, _) = sealed_of(&store, &key);
    m.set_save_screen(id, false).unwrap();
    store.exec(|_| Ok(())).unwrap();
    let k = key.clone();
    let has = move |store: &Store| -> bool {
        let k = k.clone();
        store.exec(move |db| Ok(db.conn().query_row("SELECT count(*) FROM snapshots WHERE session_uuid = ?1", [&k], |r| r.get::<_, i64>(0))? > 0)).unwrap()
    };
    assert!(!has(&store), "its saved screen outlived saving off");
    assert_none_of(dir.path(), &snap, "after saving off");
    assert!(m.list().iter().any(|s| s.session_id == id && s.save_screen == Some(false)), "the session says its screen is not saved");
    let before = m.output_bytes(id).unwrap();
    std::thread::sleep(Duration::from_millis(3500));
    assert!(m.output_bytes(id).unwrap() > before, "it was to keep writing");
    assert_eq!(m.flush().unwrap(), 0);
    assert!(!has(&store), "a screen was saved with saving off");
    // On again: saved at its next save.
    m.set_save_screen(id, true).unwrap();
    m.kill_all();
}
