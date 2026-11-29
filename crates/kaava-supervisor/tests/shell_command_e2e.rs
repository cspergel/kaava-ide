//! Shell profiles' command live (`kaava_ipc::shell`; approved 2026-11-29): the real server and real
//! ConPTY, in-process, no state database. A shell `spawn` with a `command` runs that program with
//! exactly those arguments (each quoted for `CreateProcessW` as the MSVC runtime parses it: spaces,
//! quotes, trailing backslashes, an empty one), a Claude tab never takes one, and every refusal is
//! an `error` with nothing started. No real Claude: the "Claude" here is an empty file named
//! `claude.exe`, which is refused before anything could run it.
mod common;

use std::{path::Path, sync::Arc};

use common::Client;
use kaava_ipc::{ClientMsg, FEATURE_SHELL_COMMAND, Program, ServerMsg, SessionId, ShellCommand};
use kaava_supervisor::{
    server::{ServerConfig, serve_with},
    session::SessionManager,
};
use tokio::{net::TcpListener, sync::Notify};

const TOKEN: &str = "secret";
/// Prints `fake-codex argv: <its arguments, as Rust's Debug shows a Vec<String>>` and waits on its
/// input: a program that says exactly which arguments it was given.
const ARGV: &str = env!("CARGO_BIN_EXE_kaava-test-fake-codex");

struct Server {
    port: u16,
    manager: Arc<SessionManager>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.manager.kill_all();
    }
}

async fn start() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    common::bundled_conpty();
    let manager = Arc::new(SessionManager::new(1 << 20));
    tokio::spawn(serve_with(listener, TOKEN.into(), Arc::clone(&manager), Arc::new(Notify::new()), ServerConfig::default()));
    Server { port, manager }
}

fn spawn(program: Program, cwd: Option<&Path>, command: Option<ShellCommand>) -> ClientMsg {
    ClientMsg::Spawn { program, cwd: cwd.map(|c| c.to_string_lossy().into_owned()), cols: 400, rows: 30, profile: None, command: command.map(Box::new) }
}

async fn spawned(c: &mut Client, m: ClientMsg) -> kaava_ipc::SessionInfo {
    c.send(&m).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    session
}

/// Session `id`'s exit code, once it has ended (asked of `list`, so an `exited` already gone by
/// is not missed).
async fn exited(c: &mut Client, id: SessionId) -> Option<u32> {
    let deadline = std::time::Instant::now() + common::T;
    loop {
        c.send(&ClientMsg::List).await;
        let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
        let s = sessions.into_iter().find(|s| s.session_id == id).expect("the session is listed");
        if !s.alive {
            return s.exit_code;
        }
        assert!(std::time::Instant::now() < deadline, "session {id} did not end");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn the_welcome_lists_the_feature() {
    let srv = start().await;
    let mut c = Client::connect_raw(srv.port).await;
    c.send(&ClientMsg::Hello { token: TOKEN.into(), role: None }).await;
    let ServerMsg::Welcome { features, .. } = c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await else { unreachable!() };
    assert!(features.iter().any(|f| f == FEATURE_SHELL_COMMAND), "{features:?}");
}

/// A shell profile's `cmd.exe /c echo …`: cmd runs (not PowerShell), in the folder asked for, says
/// the words and exits 0; the tab is a shell named for its program.
#[tokio::test]
async fn a_shell_spawn_with_a_command_runs_that_program() {
    let srv = start().await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = Client::connect(srv.port, TOKEN).await;
    // `%CD%` is cmd's own: PowerShell would print it as it is.
    let command = ShellCommand::new("cmd.exe", &["/c", "echo", "kaava-shell-%CD%-ok"]);
    let s = spawned(&mut c, spawn(Program::Shell, Some(dir.path()), Some(command))).await;
    assert_eq!((s.program, s.title.as_str()), (Program::Shell, format!("S{:02} · cmd", s.session_id).as_str()));
    c.attach(s.session_id).await;
    let want = format!("kaava-shell-{}-ok", dir.path().display());
    c.output_until(s.session_id, &want).await;
    assert_eq!(exited(&mut c, s.session_id).await, Some(0));
    // The same message without `command` is the shell it always was (PowerShell).
    let plain = spawned(&mut c, spawn(Program::Shell, Some(dir.path()), None)).await;
    assert!(plain.title.ends_with("Shell"), "{plain:?}");
}

/// Each argument reaches the program as itself: spaces, quotes, backslashes before a quote and at
/// the end, an empty one, a `%` and a `^` (nothing a shell would expand on the way).
#[tokio::test]
async fn each_argument_arrives_exactly_as_given() {
    let srv = start().await;
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("argv-echo.exe");
    std::fs::copy(ARGV, &exe).unwrap();
    std::fs::write(format!("{}.codex-home", exe.display()), dir.path().to_string_lossy().as_bytes()).unwrap();
    let args = ["two words", r#"say "hi""#, r"C:\Program Files\", r#"a\"b"#, r"a\\b c", "", r"trail\\", "100%PATH%^&|", "plain"];
    let mut c = Client::connect(srv.port, TOKEN).await;
    let s = spawned(&mut c, spawn(Program::Shell, Some(dir.path()), Some(ShellCommand::new(&exe.to_string_lossy(), &args)))).await;
    assert_eq!(s.title, format!("S{:02} · argv-echo", s.session_id));
    c.attach(s.session_id).await;
    let want: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    c.output_until(s.session_id, &format!("fake-codex argv: {want:?}")).await;
    c.send(&ClientMsg::Kill { session_id: s.session_id }).await;
}

/// Every refusal is an `error`, and nothing starts: a command beside `claude`, a program that is
/// Claude Code (by an absolute path or on PATH), a relative path, a control character, a batch file,
/// one not found, an empty one. Then a good spawn still works on the same connection.
#[tokio::test]
async fn the_refusals_start_nothing() {
    let srv = start().await;
    let dir = tempfile::tempdir().unwrap();
    let claude = dir.path().join("claude.exe");
    std::fs::write(&claude, b"").unwrap();
    let batch = dir.path().join("run.cmd");
    std::fs::write(&batch, b"@echo off\r\necho no\r\n").unwrap();
    let mut c = Client::connect(srv.port, TOKEN).await;
    let cases: Vec<(ClientMsg, &str)> = vec![
        (spawn(Program::Claude, None, Some(ShellCommand::new("cmd.exe", &[]))), "shell tab only"),
        (spawn(Program::Shell, None, Some(ShellCommand::new(&claude.to_string_lossy(), &["--continue"]))), "Claude tab"),
        (spawn(Program::Shell, None, Some(ShellCommand::new(r"bin\tool.exe", &[]))), "absolute path or a bare file name"),
        (spawn(Program::Shell, None, Some(ShellCommand::new("cmd.exe", &["/c", "echo a\r\nexit"]))), "control character"),
        (spawn(Program::Shell, None, Some(ShellCommand::new(&batch.to_string_lossy(), &[]))), "batch file"),
        (spawn(Program::Shell, None, Some(ShellCommand::new("kaava-no-such-program-here", &[]))), "not found on PATH"),
        (spawn(Program::Shell, None, Some(ShellCommand::new("", &[]))), "no program"),
        (spawn(Program::Shell, None, Some(ShellCommand { exe: "cmd.exe".into(), args: vec!["a".into(); kaava_ipc::shell::MAX_ARGS + 1] })), "too long"),
    ];
    for (m, why) in cases {
        c.send(&m).await;
        let e = c.expect_error().await;
        assert!(e.contains(why), "{m:?}: {e}");
    }
    c.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = c.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert!(sessions.is_empty(), "nothing started: {sessions:?}");
    let ok = spawned(&mut c, spawn(Program::Shell, None, Some(ShellCommand::new("cmd.exe", &["/c", "exit", "3"])))).await;
    assert_eq!(exited(&mut c, ok.session_id).await, Some(3));
}
