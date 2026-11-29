//! A supervisor stop that races a spawn must never leave the spawned program running: the
//! supervisor exits right after `serve` returns, and nothing would end that program afterwards.
//!
//! A test binary of its own because it checks this process's children, which sessions of tests
//! running alongside would add to. Its tests take `LOCK` for the same reason.
mod common;

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use common::{Client, T, live_children};
use kaava_ipc::{ClientMsg, Program};
use kaava_supervisor::{pty::SpawnSpec, server::serve, session::SessionManager};
use tokio::{net::TcpListener, sync::Notify};

static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const TOKEN: &str = "secret";

/// Ends every session however the test ends, so a failure does not leave processes behind.
struct KillOnDrop(Arc<SessionManager>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        self.0.kill_all();
    }
}

fn is_console_host(name: &str) -> bool {
    name.eq_ignore_ascii_case("conhost.exe") || name.eq_ignore_ascii_case("OpenConsole.exe")
}

/// Fails unless no session program is running now, and no console host is still running after
/// `grace` (it exits on its own once the program it hosted is gone, which nobody waits for).
fn assert_no_children(grace: Duration, what: &str) {
    let programs: Vec<_> = live_children().into_iter().filter(|(_, name)| !is_console_host(name)).collect();
    assert!(programs.is_empty(), "{what}: still running: {programs:?}");
    let deadline = Instant::now() + grace;
    loop {
        let left = live_children();
        if left.is_empty() {
            return;
        }
        assert!(Instant::now() < deadline, "{what}: still running: {left:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn ignoring_close(marker: &Path) -> SpawnSpec {
    SpawnSpec {
        program: env!("CARGO_BIN_EXE_kaava-test-ctrl-close").into(),
        args: vec!["ignore".into(), marker.to_str().unwrap().into()],
        cwd: std::env::temp_dir(),
        cols: 80,
        rows: 24,
        env: None,
        restored: None,
    }
}

/// `kill_all` that lands while a session's process is still starting ends that process itself,
/// and has waited for it to be gone when it returns.
#[test]
fn kill_all_ends_and_waits_for_a_session_that_is_still_starting() {
    let _serial = LOCK.blocking_lock();
    let dir = tempfile::tempdir().unwrap();
    common::bundled_conpty();
    let m = Arc::new(SessionManager::new(1 << 16));
    let _cleanup = KillOnDrop(Arc::clone(&m));
    let spawn_returned = AtomicBool::new(false);
    let in_window = std::thread::scope(|scope| {
        let killer = scope.spawn(|| {
            // A fresh manager's first session is 1. Spin until it is registered (still starting).
            let deadline = Instant::now() + T;
            while m.write(1, b"").is_err_and(|e| e.to_string().contains("no session")) {
                assert!(Instant::now() < deadline, "session never appeared");
            }
            let in_window = !spawn_returned.load(Ordering::SeqCst);
            m.kill_all();
            // Not merely marked for a kill once it has started: `kill_all` saw it through.
            let after = m.write(1, b"").err().map(|e| e.to_string()).unwrap_or_default();
            assert!(!after.contains("still starting"), "kill_all returned while the session was still starting");
            in_window
        });
        // Ok (killed once started) or refused: either way nothing may survive `kill_all`.
        let _ = m.spawn(Program::Shell, ignoring_close(&dir.path().join("closed")));
        spawn_returned.store(true, Ordering::SeqCst);
        killer.join().unwrap()
    });
    assert!(in_window, "kill_all landed after spawn returned; the test did not exercise the startup window");
    // Ended by `kill_all` before it returned, not by a background thread that the supervisor's
    // exit would cut short.
    assert_no_children(Duration::from_secs(2), "after kill_all returned");
    assert!(m.spawn(Program::Shell, ignoring_close(&dir.path().join("late"))).is_err_and(|e| e.to_string().contains("stopping")));
}

/// A client's `spawn` and a `shutdown` arriving together, in either order and at varying
/// distances: once `serve` has returned, no session program is running and none starts later.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_spawn_racing_shutdown_never_outlives_serve() {
    let _serial = LOCK.lock().await;
    let spawn = ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24, profile: None, command: None };
    for (spawn_first, delay_ms) in [(true, 0), (true, 0), (true, 5), (true, 20), (true, 50), (true, 100), (true, 200), (false, 0), (false, 50)] {
        let what = if spawn_first { format!("spawn {delay_ms} ms before shutdown") } else { format!("spawn {delay_ms} ms after shutdown") };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        common::bundled_conpty();
        let manager = Arc::new(SessionManager::new(1 << 16));
        let _cleanup = KillOnDrop(Arc::clone(&manager));
        let task = tokio::spawn(serve(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new())));

        let mut c = Client::connect(port, TOKEN).await;
        let (first, second) = if spawn_first { (&spawn, &ClientMsg::Shutdown) } else { (&ClientMsg::Shutdown, &spawn) };
        c.send(first).await;
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        c.send(second).await;
        tokio::time::timeout(T, task).await.expect("serve did not return").unwrap().unwrap();

        // Give a spawn that escaped the shutdown time to show up.
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_no_children(Duration::from_secs(2), &what);
    }
}

/// Once shutdown starts, the port stops accepting at once, not only after every session has
/// closed (up to the close grace and more): meanwhile its endpoint must not read as live, so a
/// launcher starts (and waits for) a fresh supervisor instead of handing out one that is going away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_stops_accepting_before_sessions_have_closed() {
    let _serial = LOCK.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 16));
    let _cleanup = KillOnDrop(Arc::clone(&manager));
    // Ignores the close, so closing it takes the whole grace period.
    manager.spawn(Program::Shell, ignoring_close(&dir.path().join("closed"))).unwrap();
    let shutdown = Arc::new(Notify::new());
    let task = tokio::spawn(serve(listener, TOKEN.into(), Arc::clone(&manager), Arc::clone(&shutdown)));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok(), "serving before shutdown");

    shutdown.notify_one();
    let deadline = Instant::now() + Duration::from_secs(1);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(Instant::now() < deadline, "port still accepts connections while sessions close");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!task.is_finished(), "the session should still be closing (grace period)");
    tokio::time::timeout(T, task).await.expect("serve did not return").unwrap().unwrap();
    assert_no_children(Duration::from_secs(2), "after serve returned");
}
