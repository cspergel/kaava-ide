//! The real `kaava-supervisor` binary, started the way the desktop app starts it.
//!
//! Each test has its own state directory, so its own supervisor; process checks look only at the
//! tree under that supervisor's pid.
mod common;

use std::{
    io::Read,
    net::TcpListener,
    path::Path,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use common::{
    Client, Entry, Proc, descendants,
    guard::{self, StopOnDrop},
    process_tree,
};
use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, Endpoint, Program, ServerMsg, endpoint, launcher::ensure_supervisor};
use tokio_tungstenite::tungstenite::Message;

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const CONSOLE_CTRL: &str = env!("CARGO_BIN_EXE_kaava-test-console-ctrl");
const START: Duration = Duration::from_secs(15);

fn stop(state: &Path) -> Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).stdin(Stdio::null()).output().unwrap()
}

/// Its own supervisor on `state`, started as the desktop app starts it, and recorded for the guard.
fn ensure(state: &Path) -> Endpoint {
    let ep = ensure_supervisor(state, Path::new(EXE), START).expect("supervisor starts");
    guard::started(state, ep.pid);
    ep
}

fn is_console_host(name: &str) -> bool {
    name.eq_ignore_ascii_case("conhost.exe") || name.eq_ignore_ascii_case("OpenConsole.exe")
}

fn is_shell(name: &str) -> bool {
    name.eq_ignore_ascii_case("pwsh.exe") || name.eq_ignore_ascii_case("powershell.exe")
}

/// Fails unless every process in `tree` has exited. Session programs must already be gone: the
/// supervisor ends them and waits for that before it exits (they would also die, a moment later,
/// once its pseudoconsoles closed with it — not gracefully). A console host exits on its own
/// shortly after the program it hosted, so it gets a moment.
fn assert_all_exited(tree: &[Proc], what: &str) {
    for p in tree {
        let limit = if is_console_host(&p.name) { Duration::from_secs(5) } else { Duration::ZERO };
        assert!(p.exited_within(limit), "{what}: {} (pid {}) is still running", p.name, p.pid);
    }
}

/// Spawns a shell session over `c`, attaches, and waits until it runs commands.
async fn shell_session(c: &mut Client) -> kaava_ipc::SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 100, rows: 30, profile: None, command: None }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    c.attach(id).await;
    c.run_marker(id, "kaava-", "proc").await;
    id
}

/// The pid of a process that has exited.
fn dead_pid() -> u32 {
    let mut child = Command::new(r"C:\Windows\System32\whoami.exe").stdout(Stdio::null()).spawn().unwrap();
    child.wait().unwrap();
    child.id()
}

/// An endpoint naming this test process (running, so its pid and creation time match).
fn naming_this_process(port: u16) -> Endpoint {
    let pid = std::process::id();
    Endpoint { port, token: "test-token".into(), pid, started: endpoint::process_started(pid).unwrap() }
}

/// Polls `cond` every 100 ms for up to `limit`.
fn eventually(limit: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits up to `limit` for `child` to exit.
fn wait_with_timeout(child: &mut std::process::Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn detached_supervisor_keeps_sessions_across_clients_and_stops_on_request() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());

    let ep = ensure(state.path());
    let again = ensure_supervisor(state.path(), Path::new(EXE), START).unwrap();
    assert_eq!(again, ep, "second ensure must reuse the running supervisor");
    assert_eq!(endpoint::read(state.path()), Some(ep.clone()), "the endpoint comes from the file");
    let supervisor = Proc::open(ep.pid, "kaava-supervisor.exe").expect("the endpoint's pid is running");

    // First client: start a shell and run a command.
    let mut a = Client::connect(ep.port, &ep.token).await;
    let id = shell_session(&mut a).await;
    a.close().await;

    // The client is gone; a new one reattaches. The session is the same live shell: its history
    // is replayed, and it runs a new command.
    let mut b = Client::connect(ep.port, &ep.token).await;
    b.attach(id).await;
    b.output_until(id, "kaava-proc").await;
    b.run_marker(id, "kaava-", "again").await;

    // Ctrl+C still interrupts a session's foreground program (the supervisor ignores Ctrl+C
    // itself; its sessions must not).
    b.input(id, "Write-Output ('sle' + 'eping'); Start-Sleep -Seconds 60\r").await;
    b.output_until(id, "sleeping").await;
    let interrupted = Instant::now();
    b.input(id, "\x03").await;
    // The prompt comes back only once ^C has ended the 60 s sleep. (Typing before that would be
    // lost: ^C flushes the console's pending input.)
    b.output_until(id, "PS ").await;
    b.run_marker(id, "after-", "ctrl-c").await;
    assert!(interrupted.elapsed() < Duration::from_secs(20), "^C did not interrupt Start-Sleep");

    // Everything the supervisor runs, taken while the tree is whole.
    let tree = process_tree(ep.pid);
    let names: Vec<_> = tree.iter().map(|p| p.name.as_str()).collect();
    assert!(names.iter().any(|n| is_shell(n)), "the session's shell must be in the tree: {names:?}");
    assert!(names.iter().any(|n| is_console_host(n)), "its console host must be in the tree: {names:?}");
    b.close().await;

    let out = stop(state.path());
    assert!(out.status.success(), "stop failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(supervisor.exited_within(Duration::ZERO), "stop must return only once the supervisor has exited");
    assert_all_exited(&tree, "after stop");
    assert!(endpoint::read_live(state.path()).is_none(), "port must be closed after stop");
    assert!(!endpoint::endpoint_path(state.path()).exists(), "endpoint file must be removed after stop");

    let log = std::fs::read_to_string(state.path().join("supervisor.log")).unwrap();
    assert!(log.contains("listening on 127.0.0.1:") && log.contains("stopped"), "log: {log}");
    assert!(!log.contains(&ep.token), "the token must never be logged");
}

/// The production path of the bundled ConPTY (`dll_search::default_conpty_dir`, outside tests):
/// the real binary, started as the desktop app starts it, loads the `conpty.dll` beside it (build.rs
/// puts the bundle there), so its sessions' console host is the `OpenConsole.exe` beside it, not
/// System32's conhost; and `supervisor.log` says so. (The crate's other tests load the bundle from
/// the vendor directory, so only the real exe exercises this.)
#[tokio::test(flavor = "multi_thread")]
async fn the_real_binarys_sessions_run_under_the_openconsole_beside_it() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let beside = std::fs::canonicalize(Path::new(EXE).parent().unwrap()).unwrap();
    assert!(beside.join("OpenConsole.exe").is_file() && beside.join("conpty.dll").is_file(), "build.rs put no bundle in {}", beside.display());

    let ep = ensure(state.path());
    let mut c = Client::connect(ep.port, &ep.token).await;
    shell_session(&mut c).await;
    let tree = process_tree(ep.pid);
    let named = |n: &str| tree.iter().filter(|p| p.name.eq_ignore_ascii_case(n)).map(|p| common::image_path(p.pid)).collect::<Vec<_>>();
    let (open_console, conhost) = (named("OpenConsole.exe"), named("conhost.exe"));
    c.close().await;
    // The supervisor's own hidden console (it is started with CREATE_NO_WINDOW) is a conhost.exe;
    // the session's host must not be one.
    assert!(open_console.len() == 1 && conhost.len() <= 1, "one session: OpenConsole {open_console:?}, conhost {conhost:?}");
    let path = &open_console[0];
    let dir = path.as_deref().and_then(Path::parent).map(|d| std::fs::canonicalize(d).unwrap());
    assert_eq!(dir.as_deref(), Some(beside.as_path()), "the OpenConsole is not the one beside the supervisor: {path:?}");

    let out = stop(state.path());
    assert!(out.status.success(), "stop failed: {}", String::from_utf8_lossy(&out.stderr));
    let log = std::fs::read_to_string(state.path().join("supervisor.log")).unwrap();
    // Compare paths, not their spelling: CARGO_TARGET_DIR may be written with `/` separators, while
    // the supervisor logs the Windows form of its own directory.
    let prefix = "sessions run under the bundled OpenConsole in ";
    let logged = log.lines().find_map(|l| l.strip_prefix(prefix)).unwrap_or_else(|| panic!("no bundled-host line in log: {log}"));
    assert_eq!(std::fs::canonicalize(logged.trim()).unwrap(), beside, "log names another directory: {log}");
}

#[test]
fn stop_when_not_running_succeeds_quietly() {
    let state = tempfile::tempdir().unwrap();
    let out = stop(state.path());
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not running"));
}

#[test]
fn unknown_command_fails() {
    let out = Command::new(EXE).arg("strat").env("KAAVA_STATE_DIR", tempfile::tempdir().unwrap().path()).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown command"));
}

#[tokio::test(flavor = "multi_thread")]
async fn run_while_a_supervisor_is_alive_exits_and_leaves_it_alone() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let ep = ensure(state.path());

    let mut second = Command::new(EXE)
        .arg("run")
        .env("KAAVA_STATE_DIR", state.path())
        .env("KAAVA_TEST", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    guard::started(state.path(), second.id());
    let status = wait_with_timeout(&mut second, Duration::from_secs(10)).expect("a second `run` must exit, not serve");
    let mut err = String::new();
    second.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(status.success(), "{status:?} {err}");
    assert!(err.contains("already running"), "{err}");
    assert_eq!(endpoint::read_live(state.path()), Some(ep.clone()), "the first supervisor keeps its endpoint");

    // And it still works.
    let mut c = Client::connect(ep.port, &ep.token).await;
    c.send(&ClientMsg::List).await;
    c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await;
}

#[test]
fn run_replaces_the_endpoint_of_a_supervisor_that_died() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    // A crashed supervisor's file: its process is gone, and an unrelated program now listens on
    // its port.
    let squatter = TcpListener::bind("127.0.0.1:0").unwrap();
    let stale = Endpoint { port: squatter.local_addr().unwrap().port(), token: "old".into(), pid: dead_pid(), started: 1 };
    endpoint::write(state.path(), &stale).unwrap();

    let mut child = Command::new(EXE)
        .arg("run")
        .env("KAAVA_STATE_DIR", state.path())
        .env("KAAVA_TEST", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    guard::started(state.path(), child.id());
    let deadline = Instant::now() + START;
    let ep = loop {
        if let Some(ep) = endpoint::read_live(state.path()) {
            break ep;
        }
        assert!(child.try_wait().unwrap().is_none(), "`run` exited instead of replacing the stale endpoint");
        assert!(Instant::now() < deadline, "supervisor never published an endpoint");
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(ep.pid, child.id());
    assert_ne!(ep.port, stale.port);
    assert_ne!(ep.token, stale.token);
    assert!(stop(state.path()).status.success());
    assert!(wait_with_timeout(&mut child, Duration::from_secs(5)).is_some());
}

#[test]
fn launcher_starts_a_new_supervisor_when_the_recorded_one_died() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let squatter = TcpListener::bind("127.0.0.1:0").unwrap();
    let stale = Endpoint { port: squatter.local_addr().unwrap().port(), token: "old".into(), pid: dead_pid(), started: 1 };
    endpoint::write(state.path(), &stale).unwrap();

    let ep = ensure(state.path());
    assert_ne!(ep, stale);
    assert_eq!(endpoint::read(state.path()), Some(ep.clone()), "the new supervisor replaced the stale file");
    assert!(process_tree(ep.pid).first().is_some_and(|p| p.name.eq_ignore_ascii_case("kaava-supervisor.exe")));
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_and_ctrl_break_on_the_supervisors_console_do_not_stop_it() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let ep = ensure(state.path());
    let supervisor = Proc::open(ep.pid, "kaava-supervisor.exe").unwrap();
    let mut c = Client::connect(ep.port, &ep.token).await;
    // Starting a session clears the supervisor's inherited ignore-Ctrl+C flag (sessions need it
    // clear): from here on only its own handler stands between Ctrl+C and the supervisor.
    let id = shell_session(&mut c).await;

    let status = Command::new(CONSOLE_CTRL).arg(ep.pid.to_string()).status().unwrap();
    assert!(status.success(), "console-ctrl helper failed: {status}");
    // Both events reached the helper, and so the supervisor at the same moment.
    assert!(!supervisor.exited_within(Duration::from_secs(1)), "Ctrl+C / Ctrl+Break on its console killed the supervisor");
    c.run_marker(id, "still-", "here").await;
    assert_eq!(endpoint::read_live(state.path()), Some(ep));
}

/// Closing the supervisor's console (CTRL_CLOSE_EVENT; logoff and shutdown are handled the same
/// way) shuts it down as `stop` does: sessions are closed, the endpoint file is removed.
#[tokio::test(flavor = "multi_thread")]
async fn closing_the_supervisors_console_shuts_it_down_gracefully() {
    use kaava_supervisor::conpty::{self, PseudoConsole};
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};

    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    // Run it in a pseudoconsole this test owns, so the test can close that console: whatever
    // console host this test binary gets (the inbox one: there is no bundle beside it), never a
    // conpty.dll from PATH.
    let host = kaava_supervisor::dll_search::load_conpty().unwrap();
    let (console, mut reader, mut writer) = PseudoConsole::open(100, 30, conpty::session_flags(host, false)).unwrap();
    let mut cmd = conpty::Command::new(EXE);
    cmd.arg("run");
    cmd.env("KAAVA_STATE_DIR", state.path());
    cmd.env("KAAVA_TEST", "1");
    cmd.cwd(state.path());
    let child = console.spawn(&cmd).unwrap();
    // SAFETY: the child's handle, open while it lives.
    guard::started(state.path(), unsafe { windows_sys::Win32::System::Threading::GetProcessId(child.as_raw_handle()) });
    let exited = |ms: u32| unsafe { WaitForSingleObject(child.as_raw_handle(), ms) == WAIT_OBJECT_0 };
    // Drain the console's output (it blocks otherwise), answering its startup cursor query as a
    // terminal does: the program does not run until it is answered (when the host asks it).
    let drain = std::thread::spawn(move || {
        let (mut buf, mut seen, mut answered) = ([0u8; 4096], Vec::new(), false);
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            if !answered {
                seen.extend_from_slice(&buf[..n]);
                if seen.windows(4).any(|w| w == b"[6n") {
                    answered = writer.write_all(b"[1;1R").is_ok();
                }
            }
        }
    });

    let deadline = Instant::now() + START;
    let ep = loop {
        if let Some(ep) = endpoint::read_live(state.path()) {
            break ep;
        }
        assert!(!exited(0), "supervisor exited during startup");
        assert!(Instant::now() < deadline, "supervisor never published an endpoint");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let mut c = Client::connect(ep.port, &ep.token).await;
    shell_session(&mut c).await;
    let tree = process_tree(ep.pid);
    assert!(tree.iter().any(|p| is_shell(&p.name)), "{tree:?}");
    let supervisor = Proc::open(ep.pid, "kaava-supervisor.exe").unwrap();

    // ClosePseudoConsole: CTRL_CLOSE_EVENT to the supervisor.
    let closer = std::thread::spawn(move || drop(console));
    assert!(supervisor.exited_within(Duration::from_secs(15)), "supervisor did not exit after its console closed");
    assert!(!endpoint::endpoint_path(state.path()).exists(), "a graceful shutdown removes the endpoint file");
    assert_all_exited(&tree, "after the console closed");
    closer.join().unwrap();
    let _ = drain.join();
    assert!(exited(10_000), "the supervisor process is still running");
}

/// The endpoint file vanishing (or being overwritten) under a running supervisor must not leave it
/// running but unreachable: it puts its own file back.
#[test]
fn a_running_supervisor_restores_its_endpoint_file() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let ep = ensure(state.path());
    let supervisor = Proc::open(ep.pid, "kaava-supervisor.exe").unwrap();

    std::fs::remove_file(endpoint::endpoint_path(state.path())).unwrap();
    assert!(eventually(Duration::from_secs(10), || endpoint::read(state.path()) == Some(ep.clone())), "deleted file was not restored");
    assert_eq!(endpoint::read_live(state.path()), Some(ep.clone()));

    let other = Endpoint { port: 1, token: "not-its-token".into(), pid: dead_pid(), started: 1 };
    endpoint::write(state.path(), &other).unwrap();
    assert!(eventually(Duration::from_secs(10), || endpoint::read(state.path()) == Some(ep.clone())), "replaced file was not restored");
    // Restored atomically (no temp file left behind) and private, like the original.
    let names: Vec<_> = std::fs::read_dir(state.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(!names.iter().any(|n| n.to_string_lossy().ends_with(".tmp")), "{names:?}");

    let out = stop(state.path());
    assert!(out.status.success(), "stop failed: {}", String::from_utf8_lossy(&out.stderr));
    assert!(supervisor.exited_within(Duration::ZERO));
    assert!(!endpoint::endpoint_path(state.path()).exists(), "its file must not be restored after it stopped");
}

/// An option it does not know stops it before it opens, or makes, any folder: ignored, `--state-dir`
/// would have it run on the user's own.
#[test]
fn an_unknown_option_is_refused_before_any_folder_is_opened() {
    let scratch = tempfile::tempdir().unwrap();
    let state = scratch.path().join("state");
    let _guard = StopOnDrop(state.clone());
    for cmd in ["stop", "run"] {
        let out = std::process::Command::new(EXE).args([cmd, "--state-dir", "elsewhere"]).env("KAAVA_STATE_DIR", &state).env("KAAVA_TEST", "1").stdin(std::process::Stdio::null()).output().unwrap();
        assert!(!out.status.success(), "{cmd}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("--state-dir"), "{cmd}: it says which");
        assert!(!state.exists(), "{cmd}: a folder was made");
    }
}

/// It is told of the change rather than polling for it: the file is back at once, every time.
/// (A poll every 2 s fails this: each deletion after the first comes just after a check.)
#[test]
fn a_deleted_endpoint_file_is_back_at_once() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let ep = ensure(state.path());
    for round in 1..=3 {
        std::fs::remove_file(endpoint::endpoint_path(state.path())).unwrap();
        let deleted = Instant::now();
        assert!(eventually(Duration::from_secs(10), || endpoint::read(state.path()) == Some(ep.clone())), "round {round}: not restored");
        let took = deleted.elapsed();
        assert!(took < Duration::from_secs(1), "round {round}: restored after {took:?}");
    }
    let out = stop(state.path());
    assert!(out.status.success(), "stop failed: {}", String::from_utf8_lossy(&out.stderr));
}

/// A rewrite that failed is tried again on a timer, not only on the next change: here the change
/// that unblocks it (a directory removed) is not one the keeper is told of.
#[test]
fn a_failed_rewrite_is_retried_without_a_change_to_wait_for() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let ep = ensure(state.path());
    // `endpoint::write` cannot clear its temp file while a directory has that name.
    let blocker = state.path().join("supervisor.json.tmp");
    std::fs::create_dir(&blocker).unwrap();
    std::fs::remove_file(endpoint::endpoint_path(state.path())).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(endpoint::read(state.path()), None, "rewritten despite the blocker");
    std::fs::remove_dir(&blocker).unwrap();
    let retried = eventually(Duration::from_secs(6), || endpoint::read(state.path()) == Some(ep.clone()));
    if !retried {
        endpoint::write(state.path(), &ep).unwrap(); // so that the guard can still stop it
    }
    assert!(retried, "not retried");
    let out = stop(state.path());
    assert!(out.status.success(), "stop failed: {}", String::from_utf8_lossy(&out.stderr));
}

/// A one-connection WebSocket server standing in for a process that does not accept the endpoint
/// file's token: after the client's first message it sends `reply`, or closes if `None`. Returns
/// its port and, once the client is gone, every text message that client sent.
async fn fake_supervisor(reply: Option<ServerMsg>) -> (u16, tokio::task::JoinHandle<Vec<String>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        // Liveness probes connect and close at once: the client is the first to complete a handshake.
        let mut ws = loop {
            let (stream, _) = listener.accept().await.unwrap();
            if let Ok(ws) = tokio_tungstenite::accept_async(stream).await {
                break ws;
            }
        };
        let mut got = Vec::new();
        let mut replied = false;
        while let Ok(Some(Ok(frame))) = tokio::time::timeout(Duration::from_secs(30), ws.next()).await {
            if let Message::Text(t) = frame {
                got.push(t.to_string());
            }
            if !replied {
                replied = true;
                match &reply {
                    Some(m) => ws.send(Message::Text(serde_json::to_string(m).unwrap().into())).await.unwrap(),
                    None => {
                        let _ = ws.close(None).await;
                    }
                }
            }
        }
        got
    });
    (port, task)
}

/// `stop` must not report success, or send `shutdown`, to a process that does not welcome the
/// token: the endpoint is stale (or an impostor's), and that process is not the supervisor.
#[tokio::test(flavor = "multi_thread")]
async fn stop_refuses_a_listener_that_does_not_welcome_the_token() {
    for reply in [Some(ServerMsg::Error { message: "unauthorized".into() }), None] {
        let state = tempfile::tempdir().unwrap();
        let (port, server) = fake_supervisor(reply.clone()).await;
        let ep = naming_this_process(port);
        endpoint::write(state.path(), &ep).unwrap();

        let path = state.path().to_path_buf();
        let out = tokio::task::spawn_blocking(move || stop(&path)).await.unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{reply:?}: stop claimed success: {err}");
        assert!(err.contains("did not accept"), "{reply:?}: {err}");
        assert!(!err.contains("stopped"), "{reply:?}: {err}");
        let sent = server.await.unwrap();
        let hello = serde_json::to_string(&ClientMsg::Hello { token: ep.token.clone(), role: None }).unwrap();
        assert_eq!(sent, [hello], "{reply:?}: stop may only say hello to an unwelcoming listener");
    }
}

/// Something accepts connections on the endpoint's port but never answers the WebSocket handshake
/// (a hung supervisor, or another program). `stop` must give up, not hang.
#[test]
fn stop_gives_up_on_a_listener_that_never_answers() {
    let state = tempfile::tempdir().unwrap();
    let silent = TcpListener::bind("127.0.0.1:0").unwrap(); // the OS completes connections; nobody reads
    endpoint::write(state.path(), &naming_this_process(silent.local_addr().unwrap().port())).unwrap();

    let mut child = Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state.path()).stdin(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    let status = wait_with_timeout(&mut child, Duration::from_secs(20)).expect("stop hung on a silent listener");
    let mut err = String::new();
    child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(!status.success(), "{err}");
    assert!(err.contains("did not accept"), "{err}");
}

/// The endpoint's pid now belongs to another process (here: this test), and something listens on
/// its port: that is not the supervisor, so `stop` must not even connect.
#[test]
fn stop_treats_a_reused_pid_as_not_running() {
    let state = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut ep = naming_this_process(listener.local_addr().unwrap().port());
    ep.started -= 1; // an earlier process that had this pid
    endpoint::write(state.path(), &ep).unwrap();

    let out = stop(state.path());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("not running"), "{err}");
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "stop connected to the process that reuses the pid");
}

/// A supervisor that is shutting down has closed its port but is still running (closing its
/// sessions, its exe still locked). `stop` must wait for it to exit rather than report it as not
/// running. Stood in for by a process that runs until the test ends it, once `stop` has said it is
/// waiting and has gone on waiting for 2 s: so the stand-in is alive whenever `stop` looks, however
/// slowly a loaded machine starts `stop` (a stand-in that left after 2 s by itself could be gone
/// first, and `stop` then rightly said "not running").
#[test]
fn stop_waits_for_a_supervisor_that_is_already_shutting_down() {
    use std::io::{BufRead, BufReader};
    /// Ends a process the test started, also when an assertion fails.
    struct KillOnDrop(std::process::Child);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let state = tempfile::tempdir().unwrap();
    let mut exiting = KillOnDrop(
        Command::new(r"C:\Windows\System32\PING.EXE")
            .args(["-n", "600", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let closed_port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let started = endpoint::process_started(exiting.0.id()).expect("the stand-in is running");
    endpoint::write(state.path(), &Endpoint { port: closed_port, token: "t".into(), pid: exiting.0.id(), started }).unwrap();

    let mut stopping = KillOnDrop(
        Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state.path()).stdin(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap(),
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let stderr = stopping.0.stderr.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let mut err = String::new();
    while !err.contains("shutting down") {
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(line) => err += &(line + "\n"),
            Err(_) => panic!("stop did not say it is waiting: {err}"),
        }
    }
    let waiting = Instant::now() + Duration::from_secs(2);
    while Instant::now() < waiting {
        assert!(stopping.0.try_wait().unwrap().is_none(), "stop returned while the supervisor was still running: {err}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(exiting.0.try_wait().unwrap().is_none(), "the stand-in left by itself");
    let _ = exiting.0.kill();
    let _ = exiting.0.wait();
    let status = wait_with_timeout(&mut stopping.0, Duration::from_secs(60)).expect("stop did not return once the supervisor exited");
    err.extend(rx.iter().map(|line| line + "\n"));
    assert!(status.success(), "{status:?} {err}");
    assert!(err.contains("stopped"), "{err}");
}

#[test]
fn process_tree_does_not_follow_a_reused_parent_pid() {
    let e = |pid, ppid, created| Entry { pid, ppid, name: format!("p{pid}.exe"), created };
    let all = [
        e(10, 1, Some(100)),
        e(11, 10, Some(150)), // the root's child
        e(12, 11, Some(160)), // and grandchild
        e(13, 10, Some(50)),  // older than the root: started by an earlier process that had pid 10
        e(14, 13, Some(60)),  // ... and its child
        e(15, 10, None),      // creation time unknown: cannot be shown to be the root's
    ];
    let mut tree = descendants(&all, 10);
    tree.sort_unstable();
    assert_eq!(tree, [10, 11, 12]);
}

/// Ends `pid` if it is still one of this test's supervisors: the cleanup of a test whose guard
/// failed it, so that even a failing run of it leaves nothing behind.
fn end_if_left(pid: u32, at: u64) {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
    };
    if guard::running(pid, at) {
        // SAFETY: a handle opened and closed here.
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                TerminateProcess(h, 1);
                CloseHandle(h);
            }
        }
    }
}

/// The guard on a panic. A test that panics in its scope leaves no supervisor of its state folder
/// running: one `stop` can reach is stopped gracefully (its endpoint file removed, as `stop` does);
/// one `stop` can't (its file deleted and its rewrite blocked: `stop` says "not running") is ended
/// by the pid it started, as a test leaking it once locked the exe for the next build. A pid
/// recorded there that isn't this test's supervisor exe is left alone.
#[test]
fn a_test_that_panics_leaves_no_supervisor_of_its_state_folder_running() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let panicked = |f: &mut dyn FnMut()| catch_unwind(AssertUnwindSafe(f)).is_err();

    // Reachable: stopped through `stop`.
    let state = tempfile::tempdir().unwrap();
    let mut ran = None;
    assert!(panicked(&mut || {
        let _guard = StopOnDrop(state.path().to_path_buf());
        let ep = ensure(state.path());
        ran = Some((ep.pid, ep.started));
        panic!("a deliberate panic, inside the guard's scope");
    }));
    let (pid, at) = ran.take().expect("the supervisor started");
    let left = guard::running(pid, at);
    end_if_left(pid, at);
    assert!(!left, "the supervisor (pid {pid}) outlived its panicking test");
    assert!(!endpoint::endpoint_path(state.path()).exists(), "not stopped through `stop`: its endpoint file is still there");

    // Unreachable by `stop`: ended by its pid.
    let state = tempfile::tempdir().unwrap();
    assert!(panicked(&mut || {
        let _guard = StopOnDrop(state.path().to_path_buf());
        let ep = ensure(state.path());
        ran = Some((ep.pid, ep.started));
        std::fs::create_dir(state.path().join("supervisor.json.tmp")).unwrap();
        std::fs::remove_file(endpoint::endpoint_path(state.path())).unwrap();
        let out = stop(state.path());
        assert!(String::from_utf8_lossy(&out.stderr).contains("not running"), "`stop` still reaches it: the test has no teeth");
        panic!("a deliberate panic, inside the guard's scope");
    }));
    let (pid, at) = ran.take().expect("the supervisor started");
    let left = guard::running(pid, at);
    end_if_left(pid, at);
    assert!(!left, "the supervisor (pid {pid}) that `stop` can't reach outlived its panicking test");

    // Not a supervisor: a pid recorded on the folder whose image is another exe.
    let state = tempfile::tempdir().unwrap();
    let mut other = Command::new(r"C:\Windows\System32\PING.EXE").args(["-n", "60", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
    assert!(panicked(&mut || {
        let _guard = StopOnDrop(state.path().to_path_buf());
        guard::started(state.path(), other.id());
        panic!("a deliberate panic, inside the guard's scope");
    }));
    let alive = other.try_wait().unwrap().is_none();
    let _ = other.kill();
    let _ = other.wait();
    assert!(alive, "the guard ended a process that is not its supervisor");
}
