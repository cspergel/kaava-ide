//! Saved screens on real sessions (Phase 1 plan, Task 7): a session's screen goes to `state.db`
//! 2 s after its output goes quiet and again at its exit, sealed; a `flush` saves at once; nothing
//! wakes while nothing changes; and nothing is saved under a restore mode that keeps no screens.
//! The schedule's exact times are `state::saver`'s tests, on a virtual clock.
mod common;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use kaava_ipc::{Program, RestoreMode};
use kaava_supervisor::{
    pty::SpawnSpec,
    session::SessionManager,
    state::{Store, snapshots},
};

fn cmd(script: &str) -> SpawnSpec {
    SpawnSpec { program: "cmd.exe".into(), args: vec!["/c".into(), script.into()], cwd: std::env::temp_dir(), cols: 100, rows: 30, env: None, restored: false }
}

fn manager(dir: &std::path::Path) -> (SessionManager, Arc<Store>) {
    common::bundled_conpty();
    let store = Arc::new(Store::open(dir).unwrap());
    (SessionManager::new(1 << 20).with_store(Arc::clone(&store)).unwrap(), store)
}

/// Session `key`'s saved screen as text, if it has one.
fn saved(store: &Store, key: &str) -> Option<String> {
    let key = key.to_owned();
    store.exec(move |db| Ok(snapshots::load(db, &key).map_err(|e| anyhow::anyhow!("{e:?}"))?)).unwrap().map(|s| String::from_utf8_lossy(&s.stream).into_owned())
}

/// Waits up to `limit` for `done`.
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

fn output_has(m: &SessionManager, id: u32, needle: &str) -> bool {
    m.raw_scrollback(id).is_some_and(|b| String::from_utf8_lossy(&b).contains(needle))
}

#[test]
fn a_quiet_session_is_saved_two_seconds_later_and_again_at_its_exit() {
    let dir = tempfile::tempdir().unwrap();
    let (m, store) = manager(dir.path());
    let info = m.spawn(Program::Shell, cmd("echo kaava-save-marker& ping -n 7 127.0.0.1 >nul& echo kaava-bye& exit 3")).unwrap();
    let (id, key) = (info.session_id, info.key.unwrap());
    assert!(wait(Duration::from_secs(20), || output_has(&m, id, "kaava-save-marker")));
    let shown = Instant::now();
    assert_eq!(saved(&store, &key), None, "saved while it still wrote");
    // Quiet now (ping prints nothing): saved about 2 s later, before it says goodbye.
    assert!(wait(Duration::from_secs(5), || saved(&store, &key).is_some()), "never saved after it went quiet");
    let waited = shown.elapsed();
    assert!(waited >= Duration::from_millis(1500), "saved {waited:?} after its output: before it went quiet for 2 s");
    let first = saved(&store, &key).unwrap();
    assert!(first.contains("kaava-save-marker") && !first.contains("kaava-bye"), "{first:?}");
    // Its exit saves the final screen at once.
    assert!(wait(Duration::from_secs(20), || !m.is_alive(id)));
    assert!(wait(Duration::from_secs(2), || saved(&store, &key).is_some_and(|s| s.contains("kaava-bye"))), "the final screen was not saved at the exit");
    let (_, saves) = m.saver_counts();
    assert!(saves >= 2, "{saves} saves");
    // The row and its screen agree on the offset.
    let k = key.clone();
    let (row, snap): (i64, i64) = store
        .exec(move |db| Ok(db.conn().query_row("SELECT s.last_saved_offset, p.stream_offset FROM sessions s JOIN snapshots p ON p.session_uuid = s.uuid WHERE s.uuid = ?1", [&k], |r| Ok((r.get(0)?, r.get(1)?)))?))
        .unwrap();
    assert_eq!(row, snap);
    // Sealed: the marker is nowhere in the file in the clear.
    store.exec(|db| Ok(db.conn().execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?)).unwrap();
    let raw = std::fs::read(dir.path().join("state.db")).unwrap();
    assert!(!raw.windows(17).any(|w| w == b"kaava-save-marker"), "a screen is stored in the clear");
}

#[test]
fn a_flush_saves_at_once_and_nothing_wakes_while_nothing_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (m, store) = manager(dir.path());
    let info = m.spawn(Program::Shell, cmd("echo kaava-flush-marker& ping -n 9 127.0.0.1 >nul")).unwrap();
    let (id, key) = (info.session_id, info.key.unwrap());
    assert!(wait(Duration::from_secs(20), || output_has(&m, id, "kaava-flush-marker")));
    let flushed = m.flush().unwrap();
    assert!(flushed >= 1, "nothing was dirty?");
    let now = saved(&store, &key).expect("flushed and written when flush returned");
    assert!(now.contains("kaava-flush-marker"));
    // Clean: a second flush saves nothing; and with nothing new, the saver never wakes.
    assert_eq!(m.flush().unwrap(), 0);
    let (woke, saves) = m.saver_counts();
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(m.saver_counts(), (woke, saves), "the saver woke while nothing changed");
    m.kill_all();
}

#[test]
fn nothing_is_saved_under_a_restore_mode_that_keeps_no_screens() {
    let dir = tempfile::tempdir().unwrap();
    let (m, store) = manager(dir.path());
    m.set_restore_mode(RestoreMode::Tabs);
    let info = m.spawn(Program::Shell, cmd("echo kaava-unsaved& ping -n 4 127.0.0.1 >nul& exit 2")).unwrap();
    let (id, key) = (info.session_id, info.key.unwrap());
    assert!(wait(Duration::from_secs(20), || !m.is_alive(id)));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(saved(&store, &key), None);
    assert_eq!(m.flush().unwrap(), 0);
    assert_eq!(m.saver_counts().1, 0);
}
