//! The bridge's lifecycle in the supervisor (the phone companion plan, CP9 and Task 5; gate PH1),
//! with a stand-in bridge (`kaava-test-fake-bridge`): off is no process; the `phone` setting
//! starts it with its fixed argv and stops it; a crash is restarted at most 3 times, then Phone
//! pauses with a reason; the bridge's own role can't turn it on.
mod common;

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use common::Client;
use kaava_ipc::{ClientMsg, NOT_ALLOWED_FOR_ROLE, Role, ServerMsg};
use kaava_supervisor::{
    bridge_host::{BridgeConfig, BridgeHost, MAX_RESTARTS},
    server::{ServerConfig, serve_with},
    session::SessionManager,
    state::Store,
};
use tokio::{net::TcpListener, sync::Notify};

const FAKE: &str = env!("CARGO_BIN_EXE_kaava-test-fake-bridge");
const TOKEN: &str = "secret";
/// Every wait's bound.
const T: Duration = Duration::from_secs(15);

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + T;
    while !done() {
        assert!(Instant::now() < end, "{what}: not within {T:?}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn starts(state: &Path) -> Vec<String> {
    std::fs::read_to_string(state.join("fake-bridge.log")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn alive(pid: u32) -> bool {
    common::Proc::open(pid, "kaava-test-fake-bridge.exe").is_some_and(|p| !p.exited_within(Duration::ZERO))
}

fn host(state: &Path) -> BridgeHost {
    BridgeHost::new(Some(BridgeConfig { exe: FAKE.into(), state_dir: state.to_path_buf(), env: Vec::new() }))
}

#[tokio::test(flavor = "multi_thread")]
async fn off_is_no_process_on_starts_one_with_its_fixed_argv_and_off_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let h = host(dir.path());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((h.is_on(), h.pid(), h.starts()), (false, None, 0), "off: nothing");
    assert!(starts(dir.path()).is_empty(), "a bridge ran while Phone was off");

    h.set_on(true);
    h.set_on(true); // twice: still one
    until("the bridge started", || h.pid().is_some() && !starts(dir.path()).is_empty()).await;
    let pid = h.pid().unwrap();
    assert!(alive(pid));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let log = starts(dir.path());
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0], format!("start {pid} [\"--state\", {:?}]", dir.path().to_string_lossy()), "its argv is fixed");

    h.set_on(false);
    until("the bridge stopped", || h.pid().is_none()).await;
    assert!(common::Proc::open(pid, "kaava-test-fake-bridge.exe").is_none_or(|p| p.exited_within(T)), "the bridge was left running");
    assert!(!h.is_on());
    assert_eq!(starts(dir.path()).len(), 1);
}

/// The port a phone was paired with is the bridge's: the next one must find it free.
#[tokio::test(flavor = "multi_thread")]
async fn off_and_on_again_at_once_never_runs_two_bridges() {
    let dir = tempfile::tempdir().unwrap();
    let h = host(dir.path());
    h.set_on(true);
    until("the bridge started", || h.pid().is_some()).await;
    let first = h.pid().unwrap();
    h.set_on(false);
    h.set_on(true);
    until("the second bridge started", || h.starts() == 2 && h.pid().is_some_and(|p| p != first)).await;
    assert!(!alive(first), "the first still ran when the second started");
    // On, then off before it could start: none is left.
    h.set_on(false);
    h.set_on(true);
    h.set_on(false);
    until("stopped", || h.pid().is_none()).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!((h.pid(), h.is_on(), h.starts()), (None, false, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crashing_bridge_is_restarted_three_times_then_phone_pauses_until_turned_on_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("fake-bridge.mode"), "exit 3").unwrap();
    let h = host(dir.path());
    h.set_on(true);
    until("the bridge gave up", || h.failed().is_some()).await;
    assert_eq!(h.starts(), 1 + MAX_RESTARTS as u64, "one start and three restarts");
    assert!(h.failed().unwrap().contains("4 times"), "{:?}", h.failed());
    assert!(!h.is_on());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(starts(dir.path()).len(), 1 + MAX_RESTARTS, "restarted again after giving up");
    // Turned on again (the user, after fixing it): a fresh start, the failure cleared.
    std::fs::remove_file(dir.path().join("fake-bridge.mode")).unwrap();
    h.set_on(true);
    until("started again", || h.pid().is_some()).await;
    assert_eq!(h.failed(), None);
    h.set_on(false);
    until("stopped", || h.pid().is_none()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_phone_setting_starts_and_stops_the_bridge_and_is_kept_for_the_next_run() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    common::bundled_conpty();
    let serve = |store: Arc<Store>| async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let manager = Arc::new(SessionManager::new(1 << 20).with_store(store).unwrap());
        let shutdown = Arc::new(Notify::new());
        let config = ServerConfig { bridge: Some(BridgeConfig { exe: FAKE.into(), state_dir: state.clone(), env: Vec::new() }), ..ServerConfig::default() };
        let task = tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::clone(&shutdown), config));
        (port, manager, shutdown, task)
    };
    let store = Arc::new(Store::open(&state).unwrap());
    let (port, manager, shutdown, task) = serve(Arc::clone(&store)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(starts(&state).is_empty(), "off by default");

    // The bridge's own role can't turn Phone on (set_setting is refused for it).
    let mut b = Client::connect_raw(port).await;
    b.send(&ClientMsg::Hello { token: TOKEN.into(), role: Some(Role::Bridge) }).await;
    b.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
    b.send(&ClientMsg::SetSetting { key: "phone".into(), value: "on".into() }).await;
    assert_eq!(b.expect_error().await, NOT_ALLOWED_FOR_ROLE);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(starts(&state).is_empty(), "the role turned Phone on");

    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::SetSetting { key: "phone".into(), value: "sometimes".into() }).await;
    assert!(c.expect_error().await.contains("bad value"), "on or off only");
    c.send(&ClientMsg::SetSetting { key: "phone".into(), value: "on".into() }).await;
    until("Phone on: the bridge started", || starts(&state).len() == 1).await;
    c.send(&ClientMsg::SetSetting { key: "phone".into(), value: "off".into() }).await;
    let pid: u32 = starts(&state)[0].split_whitespace().nth(1).unwrap().parse().unwrap();
    until("Phone off: the bridge stopped", || !alive(pid)).await;
    c.send(&ClientMsg::SetSetting { key: "phone".into(), value: "on".into() }).await;
    until("on again", || starts(&state).len() == 2).await;
    let pid: u32 = starts(&state)[1].split_whitespace().nth(1).unwrap().parse().unwrap();
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;

    // The supervisor stops: the bridge goes with it.
    shutdown.notify_one();
    let _ = tokio::time::timeout(T, task).await.expect("the server stopped in time");
    until("the bridge ended with the supervisor", || !alive(pid)).await;
    manager.kill_all();
    drop(manager);
    drop(store);

    // The next run: Phone was left on, so the bridge starts at once.
    let store = Arc::new(Store::open(&state).unwrap());
    let (port, manager, shutdown, task) = serve(Arc::clone(&store)).await;
    until("the next run started the bridge", || starts(&state).len() == 3).await;
    // Turned off, then a run after that: no bridge.
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::SetSetting { key: "phone".into(), value: "off".into() }).await;
    c.send(&ClientMsg::Flush).await;
    c.expect(|m| matches!(m, ServerMsg::Flushed)).await;
    c.close().await;
    shutdown.notify_one();
    let _ = tokio::time::timeout(T, task).await.expect("stopped in time");
    manager.kill_all();
    drop(manager);
    drop(store);
    let store = Arc::new(Store::open(&state).unwrap());
    let (_port, manager, shutdown, task) = serve(store).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(starts(&state).len(), 3, "Phone was off, and the bridge started");
    shutdown.notify_one();
    let _ = tokio::time::timeout(T, task).await;
    manager.kill_all();
}
