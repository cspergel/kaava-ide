//! The real `kaava-supervisor` binary, started the way the desktop app starts it.
//!
//! Each test has its own state directory, so its own supervisor; process checks look only at the
//! tree under that supervisor's pid.
mod common;

use std::{
    io::Read,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use common::{Client, Proc, process_tree};
use kaava_ipc::{ClientMsg, Endpoint, Program, ServerMsg, endpoint, launcher::ensure_supervisor};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
const CONSOLE_CTRL: &str = env!("CARGO_BIN_EXE_kaava-test-console-ctrl");
const START: Duration = Duration::from_secs(15);

fn stop(state: &Path) -> Output {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).stdin(Stdio::null()).output().unwrap()
}

/// Never leave an orphaned supervisor behind, even when an assertion fails.
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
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
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 100, rows: 30 }).await;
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

    let ep = ensure_supervisor(state.path(), Path::new(EXE), START).expect("supervisor starts");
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
    let ep = ensure_supervisor(state.path(), Path::new(EXE), START).expect("supervisor starts");

    let mut second = Command::new(EXE)
        .arg("run")
        .env("KAAVA_STATE_DIR", state.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let status = wait_with_timeout(&mut second, Duration::from_secs(10)).expect("a second `run` must exit, not serve");
    let mut err = String::new();
    second.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(status.success(), "{err}");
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
    let stale = Endpoint { port: squatter.local_addr().unwrap().port(), token: "old".into(), pid: dead_pid() };
    endpoint::write(state.path(), &stale).unwrap();

    let mut child = Command::new(EXE)
        .arg("run")
        .env("KAAVA_STATE_DIR", state.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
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
    let stale = Endpoint { port: squatter.local_addr().unwrap().port(), token: "old".into(), pid: dead_pid() };
    endpoint::write(state.path(), &stale).unwrap();

    let ep = ensure_supervisor(state.path(), Path::new(EXE), START).expect("supervisor starts");
    assert_ne!(ep, stale);
    assert!(process_tree(ep.pid).first().is_some_and(|p| p.name.eq_ignore_ascii_case("kaava-supervisor.exe")));
}

#[tokio::test(flavor = "multi_thread")]
async fn ctrl_c_and_ctrl_break_on_the_supervisors_console_do_not_stop_it() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    let ep = ensure_supervisor(state.path(), Path::new(EXE), START).expect("supervisor starts");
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
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());
    // Run it in a pseudoconsole this test owns, so the test can close that console. The inbox
    // ConPTY, as in production: not a conpty.dll from PATH.
    kaava_supervisor::dll_search::harden_dll_search().unwrap();
    let pair = native_pty_system().openpty(PtySize { rows: 30, cols: 100, pixel_width: 0, pixel_height: 0 }).unwrap();
    let mut cmd = CommandBuilder::new(EXE);
    cmd.arg("run");
    cmd.env("KAAVA_STATE_DIR", state.path());
    cmd.cwd(state.path());
    let mut child = pair.slave.spawn_command(cmd).unwrap();
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    // Drain the console's output (it blocks otherwise), answering its startup cursor query as a
    // terminal does: the program does not run until it is answered.
    let drain = std::thread::spawn(move || {
        let (mut buf, mut seen, mut answered) = ([0u8; 4096], Vec::new(), false);
        while let Ok(n @ 1..) = reader.read(&mut buf) {
            if !answered {
                seen.extend_from_slice(&buf[..n]);
                if seen.windows(4).any(|w| w == b"\x1b[6n") {
                    answered = std::io::Write::write_all(&mut writer, b"\x1b[1;1R").is_ok();
                }
            }
        }
    });

    let deadline = Instant::now() + START;
    let ep = loop {
        if let Some(ep) = endpoint::read_live(state.path()) {
            break ep;
        }
        assert!(child.try_wait().unwrap().is_none(), "supervisor exited during startup");
        assert!(Instant::now() < deadline, "supervisor never published an endpoint");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let mut c = Client::connect(ep.port, &ep.token).await;
    shell_session(&mut c).await;
    let tree = process_tree(ep.pid);
    assert!(tree.iter().any(|p| is_shell(&p.name)), "{tree:?}");
    let supervisor = Proc::open(ep.pid, "kaava-supervisor.exe").unwrap();

    // ClosePseudoConsole: CTRL_CLOSE_EVENT to the supervisor.
    let master = pair.master;
    let closer = std::thread::spawn(move || drop(master));
    assert!(supervisor.exited_within(Duration::from_secs(15)), "supervisor did not exit after its console closed");
    assert!(!endpoint::endpoint_path(state.path()).exists(), "a graceful shutdown removes the endpoint file");
    assert_all_exited(&tree, "after the console closed");
    closer.join().unwrap();
    let _ = drain.join();
    let _ = child.wait();
}
