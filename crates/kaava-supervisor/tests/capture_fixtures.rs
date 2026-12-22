//! Records the fidelity fixtures `fixtures/vt/*.bin` (docs/plans/2026-11-23-headless-vt.md, Task 5):
//! what a session delivers, through `SessionManager` and the bundled OpenConsole, at 120x30. Run
//! by hand when a fixture must be re-recorded (then refresh the snapshots with
//! `KAAVA_UPDATE_FIXTURES=1 cargo test --test snapshot_fixtures`):
//!
//!     cargo test -p kaava-supervisor --test capture_fixtures -- --ignored --test-threads 1
//!
//! - `claude-like.bin`: `kaava-loadgen claude-like 60 --seed 1`;
//! - `flood-tail.bin`: the first 2 MiB of `kaava-loadgen flood 3 --seed 1`, cut after a line feed;
//! - `torture.bin`: `kaava-test-torture`.
use std::{path::PathBuf, time::Duration};

use kaava_ipc::Program;
use kaava_supervisor::{
    pty::SpawnSpec,
    session::{Event, SessionManager},
};
use tokio::time::timeout;

const COLS: u16 = 120;
const ROWS: u16 = 30;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/vt").join(name)
}

/// Everything a session running `program` delivers, from its start to its exit.
async fn capture(program: &str, args: &[&str], limit: Duration) -> Vec<u8> {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
    let m = SessionManager::new(256 << 20);
    let spec = SpawnSpec {
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: std::env::temp_dir(),
        cols: COLS,
        rows: ROWS,
        env: None,
        restored: None,
    };
    let info = m.spawn(Program::Shell, spec).expect("spawn");
    let mut att = m.attach(info.session_id).expect("attach");
    let mut out = att.snapshot().to_vec();
    let result = timeout(limit, async {
        while let Some(ev) = att.events.recv().await {
            match ev {
                Event::Output(_, chunk) => out.extend_from_slice(&chunk),
                Event::Exited(..) => return,
                Event::Kitty(..) | Event::Sized(..) => {}
            }
        }
    })
    .await;
    m.kill_all();
    assert!(result.is_ok(), "{program} did not exit within {limit:?}");
    out
}

fn save(name: &str, bytes: &[u8]) {
    let path = fixture(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, bytes).unwrap();
    println!("wrote {} ({} bytes)", path.display(), bytes.len());
}

#[tokio::test]
#[ignore = "records fixtures (about 70 s): run by hand"]
async fn capture_claude_like() {
    let bytes = capture(env!("CARGO_BIN_EXE_kaava-loadgen"), &["claude-like", "60", "--seed", "1"], Duration::from_secs(120)).await;
    save("claude-like.bin", &bytes);
}

#[tokio::test]
#[ignore = "records fixtures: run by hand"]
async fn capture_flood_tail() {
    let bytes = capture(env!("CARGO_BIN_EXE_kaava-loadgen"), &["flood", "3", "--seed", "1"], Duration::from_secs(60)).await;
    assert!(bytes.len() > 2 << 20, "the flood delivered only {} bytes", bytes.len());
    let cut = bytes[..2 << 20].iter().rposition(|&b| b == b'\n').expect("a line feed") + 1;
    save("flood-tail.bin", &bytes[..cut]);
}

#[tokio::test]
#[ignore = "records fixtures: run by hand"]
async fn capture_torture() {
    let bytes = capture(env!("CARGO_BIN_EXE_kaava-test-torture"), &[], Duration::from_secs(60)).await;
    save("torture.bin", &bytes);
}
