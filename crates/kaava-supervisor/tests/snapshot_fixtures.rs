//! The engine's snapshot and canonical dump of each fidelity fixture (`fixtures/vt/<name>.bin`, a
//! session's recorded output at 120x30, see `tests/capture_fixtures.rs`), committed beside it as
//! `<name>.snap` and `<name>.grid`. `apps/desktop/src/snapshot.fidelity.test.ts` holds both to a
//! reference xterm.js fed the raw stream, so the engine is held to xterm.js without either side
//! running the other. This test fails when the engine's output changes; after a deliberate change,
//! refresh them with `KAAVA_UPDATE_FIXTURES=1` and rerun the fidelity test.
use std::path::PathBuf;

use kaava_supervisor::engine::{Engine, canonical};

const FIXTURES: [&str; 3] = ["claude-like", "flood-tail", "torture"];
const COLS: u16 = 120;
const ROWS: u16 = 30;

fn path(name: &str, ext: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/vt").join(format!("{name}.{ext}"))
}

fn engine(stream: &[u8]) -> Engine {
    let mut e = Engine::new(COLS, ROWS);
    // As output arrives: in chunks (the engine's state does not depend on how it is split).
    for chunk in stream.chunks(4096) {
        e.feed(chunk);
    }
    e
}

#[test]
fn snapshots_and_dumps_are_the_committed_ones() {
    let update = std::env::var_os("KAAVA_UPDATE_FIXTURES").is_some_and(|v| v == "1");
    let mut changed = Vec::new();
    for name in FIXTURES {
        let stream = std::fs::read(path(name, "bin")).unwrap_or_else(|e| panic!("{name}.bin: {e} (record it: tests/capture_fixtures.rs)"));
        let e = engine(&stream);
        let mut snap = Vec::new();
        e.snapshot(&mut snap);
        let grid = canonical::dump(&e).into_bytes();
        for (ext, bytes) in [("snap", &snap), ("grid", &grid)] {
            let at = path(name, ext);
            if update {
                std::fs::write(&at, bytes).unwrap();
            } else if std::fs::read(&at).ok().as_ref() != Some(bytes) {
                changed.push(format!("{name}.{ext}"));
            }
        }
    }
    assert!(changed.is_empty(), "the engine's output changed for {changed:?}: if that is intended, rerun with KAAVA_UPDATE_FIXTURES=1, then `pnpm test snapshot.fidelity`");
}

#[test]
fn every_fixture_round_trips_byte_for_byte() {
    // G11: engine -> snapshot -> fresh engine -> snapshot.
    for name in FIXTURES {
        let e = engine(&std::fs::read(path(name, "bin")).unwrap());
        let mut first = Vec::new();
        e.snapshot(&mut first);
        let mut second = Vec::new();
        Engine::restore(COLS, ROWS, &first).snapshot(&mut second);
        assert!(first == second, "{name}: the snapshot of the rebuilt engine differs ({} vs {} bytes)", first.len(), second.len());
        assert_eq!(canonical::dump(&e), canonical::dump(&Engine::restore(COLS, ROWS, &first)), "{name}: the rebuilt engine's state differs");
    }
}

#[test]
fn chunking_does_not_change_the_state() {
    let stream = std::fs::read(path("torture", "bin")).unwrap();
    let mut whole = Engine::new(COLS, ROWS);
    whole.feed(&stream);
    let mut bytewise = Engine::new(COLS, ROWS);
    for b in stream.chunks(1) {
        bytewise.feed(b);
    }
    assert_eq!(canonical::dump(&whole), canonical::dump(&bytewise));
}

/// E6 (Phase 1 plan, Task 8): every fixture's snapshot, through the state database (zstd, sealed,
/// stored, loaded, opened), is the snapshot byte for byte, with its record; and it passes the audit
/// the restore runs. A record whose kitty flags are dropped is not the one saved.
#[test]
fn every_fixture_round_trips_through_the_state_database() {
    use kaava_supervisor::state::{Store, records, snapshots};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    for (i, name) in FIXTURES.iter().enumerate() {
        let e = engine(&std::fs::read(path(name, "bin")).unwrap());
        let mut stream = Vec::new();
        e.snapshot(&mut stream);
        kaava_supervisor::engine::snapshot::audit(&stream).unwrap_or_else(|why| panic!("{name}: {why}"));
        let snap = snapshots::Snapshot { stream, cols: COLS, rows: ROWS, stream_offset: 1000 + i as u64, kitty_flags: (i as u8) + 1, alt_screen: i == 0, width_table: 1 };
        let uuid = format!("00000000-0000-4000-8000-{i:012}");
        let (u, s) = (uuid.clone(), snap.clone());
        let back = store
            .exec(move |db| {
                let new = records::NewSession { uuid: u.clone(), run_id: "r".into(), program: kaava_ipc::Program::Shell, cwd: "C:\\x".into(), cols: COLS, rows: ROWS, cmdline: "x".into() };
                records::session_spawned(db, &new)?;
                snapshots::store(db, &u, &s)?;
                snapshots::load(db, &u).map_err(|e| anyhow::anyhow!("{e:?}"))
            })
            .unwrap();
        let back = back.unwrap_or_else(|| panic!("{name}: not stored"));
        assert!(back.stream == snap.stream, "{name}: the stream differs after the state database ({} vs {} bytes)", back.stream.len(), snap.stream.len());
        assert_eq!(back, snap, "{name}: the record differs");
        assert_ne!(snapshots::Snapshot { kitty_flags: 0, ..back }, snap, "{name}: the kitty flags are part of the record");
    }
}
