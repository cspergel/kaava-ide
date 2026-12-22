mod common;

use std::{
    ffi::OsString,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use kaava_ipc::Program;
use kaava_supervisor::{
    pty::{self, CLOSE_GRACE, SpawnSpec},
    session::{Attachment, Event, SessionManager},
};
use tokio::time::{timeout, timeout_at};

const T: Duration = Duration::from_secs(30);

fn spec(program: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: std::env::temp_dir(),
        cols: 80,
        rows: 24,
        env: None,
        restored: None,
    }
}

/// The CTRL_CLOSE_EVENT test helper (`tests/helpers/ctrl_close.rs`): on close it creates `marker`,
/// then exits with 42 (`graceful`) or hangs forever (`ignore`).
fn ctrl_close_helper(mode: &str, marker: &Path) -> SpawnSpec {
    spec(env!("CARGO_BIN_EXE_kaava-test-ctrl-close"), &[mode, marker.to_str().unwrap()])
}

/// Exit code of a process ended by our TerminateProcess fallback.
const TERMINATED: Option<u32> = Some(1);

/// Kills every session when a test ends, pass or fail, so no shell outlives its test.
struct Mgr(SessionManager);

/// Sessions run under the vendored ConPTY, as the supervisor exe's do (see
/// `kaava_supervisor::dll_search::use_conpty_from`: test binaries have no copy next to them).
fn bundled_conpty() {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
}

impl Mgr {
    fn new(scrollback_cap: usize) -> Self {
        bundled_conpty();
        Self(SessionManager::new(scrollback_cap))
    }
}

impl std::ops::Deref for Mgr {
    type Target = SessionManager;
    fn deref(&self) -> &SessionManager {
        &self.0
    }
}

impl Drop for Mgr {
    fn drop(&mut self) {
        self.0.kill_all();
    }
}

/// Accumulates a session's output (snapshot first, then live events).
struct Collector {
    att: Attachment,
    buf: String,
    cursor: usize,
}

impl Collector {
    fn new(att: Attachment) -> Self {
        let buf = String::from_utf8_lossy(att.snapshot()).into_owned();
        Self { att, buf, cursor: 0 }
    }

    /// Waits until `needle` appears after the previous match.
    async fn until_contains(&mut self, needle: &str) {
        let deadline = tokio::time::Instant::now() + T;
        loop {
            if let Some(pos) = self.buf[self.cursor..].find(needle) {
                self.cursor += pos + needle.len();
                return;
            }
            match timeout_at(deadline, self.att.events.recv()).await {
                Ok(Some(Event::Output(_, b))) => self.buf.push_str(&String::from_utf8_lossy(&b)),
                Ok(Some(Event::Kitty(..) | Event::Sized(..))) => {}
                Ok(Some(Event::Exited(_, code, _))) => panic!("exited ({code:?}) before {needle:?}; output:\n{}", self.buf),
                Ok(None) => panic!("event channel closed; output:\n{}", self.buf),
                Err(_) => panic!("timed out waiting for {needle:?}; output:\n{}", self.buf),
            }
        }
    }

    /// Waits for the exit event; returns (all output seen before it, exit code).
    async fn until_exit(&mut self, limit: Duration) -> (String, Option<u32>) {
        if !self.att.info.alive {
            return (self.buf.clone(), self.att.info.exit_code);
        }
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            match timeout_at(deadline, self.att.events.recv()).await {
                Ok(Some(Event::Output(_, b))) => self.buf.push_str(&String::from_utf8_lossy(&b)),
                Ok(Some(Event::Kitty(..) | Event::Sized(..))) => {}
                Ok(Some(Event::Exited(_, code, _))) => return (self.buf.clone(), code),
                Ok(None) => panic!("event channel closed; output:\n{}", self.buf),
                Err(_) => panic!("timed out waiting for exit; output:\n{}", self.buf),
            }
        }
    }

    /// Waits for the exit event of a live session; returns its code and whether Kaava ended it.
    async fn until_exit_killed(&mut self, limit: Duration) -> (Option<u32>, bool) {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            match timeout_at(deadline, self.att.events.recv()).await {
                Ok(Some(Event::Output(_, b))) => self.buf.push_str(&String::from_utf8_lossy(&b)),
                Ok(Some(Event::Kitty(..) | Event::Sized(..))) => {}
                Ok(Some(Event::Exited(_, code, killed))) => return (code, killed),
                Ok(None) => panic!("event channel closed; output:\n{}", self.buf),
                Err(_) => panic!("timed out waiting for exit; output:\n{}", self.buf),
            }
        }
    }
}

fn start(m: &SessionManager, s: SpawnSpec) -> (u32, Collector) {
    let info = m.spawn(Program::Shell, s).expect("spawn");
    let att = m.attach(info.session_id).expect("attach");
    (info.session_id, Collector::new(att))
}

/// Exit ordering under a race is covered by the slow-reader test below; this checks the plain case.
#[tokio::test]
async fn short_lived_command_output_and_exit_code_zero_are_reported() {
    let m = Mgr::new(1 << 20);
    let (_, mut c) = start(&m, spec("cmd.exe", &["/c", "echo kaava-pty-marker"]));
    let (out, code) = c.until_exit(T).await;
    assert!(out.contains("kaava-pty-marker"), "output before exit: {out:?}");
    assert_eq!(code, Some(0));
}

/// Invariant 1 at the PTY layer, with the race window held open: the output consumer is slow (as it
/// is when the session lock is contended), so the child exits while bytes are still unread. `on_exit`
/// must still come after the last `on_output`, and nothing may follow it.
#[test]
fn exit_is_reported_only_after_a_slow_reader_has_delivered_everything() {
    enum Msg {
        Out(Vec<u8>),
        Exit(Option<u32>),
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let exit_tx = tx.clone();
    let handles = pty::spawn(
        &spec("cmd.exe", &["/c", "for /L %i in (1,1,2000) do @echo slow-line-%i"]),
        move |b: &[u8]| {
            std::thread::sleep(Duration::from_millis(20));
            let _ = tx.send(Msg::Out(b.to_vec()));
        },
        move |code| {
            let _ = exit_tx.send(Msg::Exit(code));
        },
    )
    .expect("spawn");

    let mut out = Vec::new();
    let code = loop {
        match rx.recv_timeout(T).expect("timed out waiting for exit") {
            Msg::Out(b) => out.extend_from_slice(&b),
            Msg::Exit(code) => break code,
        }
    };
    assert_eq!(code, Some(0));
    assert!(String::from_utf8_lossy(&out).contains("slow-line-2000"), "last line not delivered before exit");
    // Every sender is gone once the reader and waiter threads finish; any output now is late output.
    match rx.recv_timeout(T) {
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {}
        Ok(Msg::Out(b)) => panic!("output after exit: {:?}", String::from_utf8_lossy(&b)),
        Ok(Msg::Exit(_)) => panic!("exit reported twice"),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("reader thread did not finish"),
    }
    drop(handles);
}

#[tokio::test]
async fn non_zero_exit_code_is_reported() {
    let m = Mgr::new(1 << 20);
    let (_, mut c) = start(&m, spec("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", "exit 7"]));
    assert_eq!(c.until_exit(T).await.1, Some(7));
}

/// The two core ordering guarantees, under load: a child floods output and exits, while attachments
/// are taken mid-stream. Every attachment's snapshot + live events must be byte-identical to the
/// full stream (attach is atomic: nothing lost, nothing duplicated), all of it must arrive before
/// `Exited`, and nothing may follow `Exited`.
#[tokio::test]
async fn attachments_taken_mid_stream_see_the_whole_stream_exactly_once_and_before_exit() {
    let cap = 64 << 20; // large enough that the scrollback never wraps in this test
    let m = Mgr::new(cap);
    let info = m
        .spawn(
            Program::Shell,
            spec("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", "1..40000 | % { 'flood ' + $_ }; 'kaava-' + 'flood-end'"]),
        )
        .expect("spawn");
    let id = info.session_id;

    // An attachment each time the stream has grown by `STEP` since the last one, and one once it
    // is over: spread over the whole stream however fast this machine floods. (One every 2 ms, as
    // this took them, was thousands on a loaded machine, each a copy of the scrollback under the
    // sessions lock the reader needs too: the flood slowed down, which took more of them.)
    const STEP: u64 = 4 << 10;
    let mut atts = Vec::new();
    let mut attached_at = None;
    let deadline = Instant::now() + T;
    loop {
        let produced = m.output_bytes(id).expect("the session");
        if attached_at.is_none_or(|at| produced >= at + STEP) || !m.is_alive(id) {
            let a = m.attach(id).expect("attach");
            let alive = a.info.alive;
            atts.push(a);
            if !alive {
                break;
            }
            attached_at = Some(produced);
        }
        assert!(Instant::now() < deadline, "flood did not finish");
        std::thread::sleep(Duration::from_millis(2)); // pacing between looks, not an assertion
    }
    let mid_stream = atts.iter().filter(|a| a.info.alive && !a.snapshot().is_empty()).count();
    assert!(mid_stream >= 5, "only {mid_stream} attachments landed mid-stream; the test did not exercise the race");

    let mut streams = Vec::new();
    for a in atts.iter_mut().filter(|a| a.info.alive) {
        let mut bytes = a.snapshot().to_vec();
        let code = loop {
            match timeout_at(tokio::time::Instant::now() + T, a.events.recv()).await {
                Ok(Some(Event::Output(sid, b))) => {
                    assert_eq!(sid, id);
                    bytes.extend_from_slice(&b);
                }
                Ok(Some(Event::Kitty(..) | Event::Sized(..))) => {}
                Ok(Some(Event::Exited(sid, code, _))) => {
                    assert_eq!(sid, id);
                    break code;
                }
                Ok(None) => panic!("event channel closed before exit"),
                Err(_) => panic!("timed out waiting for exit"),
            }
        };
        assert_eq!(code, Some(0));
        streams.push((a.subscriber, bytes));
    }

    // Anything still arriving now would be output delivered after the exit event; each channel
    // must close instead (waited for, not assumed closed after a fixed sleep).
    for a in &mut atts {
        match timeout_at(tokio::time::Instant::now() + T, a.events.recv()).await {
            Ok(None) => {}
            Ok(Some(ev)) => panic!("event after Exited for subscriber {}: {ev:?}", a.subscriber),
            Err(_) => panic!("channel still open after Exited for subscriber {}", a.subscriber),
        }
    }

    let full = m.attach(id).expect("attach after exit").snapshot().to_vec();
    assert!(full.len() < cap, "scrollback wrapped; raise cap");
    let full_text = String::from_utf8_lossy(&full);
    assert!(full_text.contains("kaava-flood-end"), "final line missing from the stream");
    // ConPTY's startup cursor request is answered by the supervisor and must not reach clients.
    assert!(!full_text.contains("\x1b[6n"), "cursor request leaked to clients");
    for (sub, bytes) in &streams {
        if bytes != &full {
            let at = bytes.iter().zip(&full).position(|(a, b)| a != b).unwrap_or(bytes.len().min(full.len()));
            panic!("subscriber {sub}: stream differs from full output at byte {at} (got {} bytes, full {})", bytes.len(), full.len());
        }
        assert!(String::from_utf8_lossy(bytes).contains("kaava-flood-end"));
    }
}

#[tokio::test]
async fn session_sees_a_spec_variable_and_the_kaava_terminal_variables_but_no_term() {
    let m = Mgr::new(1 << 20);
    let mut s = spec("powershell.exe", &["-NoLogo", "-NoProfile"]);
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os().filter(|(k, _)| !k.eq_ignore_ascii_case("TERM")).collect();
    env.push(("KAAVA_PTY_TEST".into(), "yes".into()));
    s.env = Some(env);
    let (id, mut c) = start(&m, s);
    m.write(id, b"'ct=' + $env:COLORTERM + ';tp=' + $env:TERM_PROGRAM + ';term=' + $env:TERM + ';mk=' + $env:KAAVA_PTY_TEST + ';'\r").unwrap();
    c.until_contains("ct=truecolor;tp=kaava;term=;mk=yes;").await;
    m.kill(id).unwrap();
}

#[tokio::test]
async fn resize_changes_the_width_the_child_sees() {
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(&m, spec("powershell.exe", &["-NoLogo", "-NoProfile"]));
    m.write(id, b"'W=' + [Console]::WindowWidth\r").unwrap();
    c.until_contains("W=80").await;
    m.resize(id, 132, 40).unwrap();
    m.write(id, b"'W=' + [Console]::WindowWidth + ';H=' + [Console]::WindowHeight\r").unwrap();
    c.until_contains("W=132;H=40").await;
    m.kill(id).unwrap();
}

#[tokio::test]
async fn ctrl_c_byte_interrupts_the_foreground_process() {
    // Production condition: the launcher starts the supervisor with CREATE_NEW_PROCESS_GROUP, which
    // makes it ignore Ctrl+C — an attribute children inherit. Reproduce that here so the test does
    // not depend on how the test runner itself was started. Only this test sets it.
    // SAFETY: a null handler with TRUE only sets this process's ignore-Ctrl+C flag.
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 1) };
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(
        &m,
        spec("powershell.exe", &["-NoProfile", "-Command", "Write-Output ('rea'+'dy'); Start-Sleep -Seconds 60"]),
    );
    c.until_contains("ready").await;
    let sent = Instant::now();
    m.write(id, b"\x03").unwrap();
    c.until_exit(Duration::from_secs(10)).await; // panics if ^C did not interrupt the 60 s sleep
    assert!(sent.elapsed() < Duration::from_secs(10));
}

/// The win32-input-mode key records the frontend sends while the app has no kitty flags set (what
/// Windows Terminal sends): Ctrl+C raises CTRL_C_EVENT and Ctrl+Break CTRL_BREAK_EVENT in the
/// session's processes, under the bundled OpenConsole as under the inbox conhost.
#[tokio::test]
async fn ctrl_c_and_ctrl_break_key_records_raise_their_console_events() {
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(&m, spec(env!("CARGO_BIN_EXE_kaava-test-ctrl-report"), &[]));
    c.until_contains("ready").await;
    // keys.ts `encodeKey`: Ctrl+C is VK 0x43, scan 0x2E, ^C, LEFT_CTRL_PRESSED; Ctrl+Break is
    // VK_CANCEL, scan 0x46, ^C, LEFT_CTRL_PRESSED | ENHANCED_KEY.
    m.write(id, b"\x1b[67;46;3;1;8;1_\x1b[67;46;3;0;8;1_").unwrap();
    c.until_contains("got CTRL_C_EVENT").await;
    m.write(id, b"\x1b[3;70;3;1;264;1_\x1b[3;70;3;0;264;1_").unwrap();
    c.until_contains("got CTRL_BREAK_EVENT").await;
    m.kill(id).unwrap();
}

#[tokio::test]
async fn kill_ends_session_then_second_kill_removes_it() {
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(&m, spec("powershell.exe", &["-NoLogo", "-NoProfile"]));
    m.kill(id).unwrap();
    c.until_exit(T).await;
    let listed = m.list().into_iter().find(|s| s.session_id == id).expect("still listed after exit");
    assert!(!listed.alive);
    let err = m.write(id, b"x").unwrap_err().to_string();
    assert!(err.contains("exited"), "{err}");
    m.kill(id).unwrap();
    assert!(m.list().iter().all(|s| s.session_id != id), "second kill must remove the exited session");
}

#[tokio::test]
async fn reattach_replays_history_from_scrollback() {
    let m = Mgr::new(1 << 20);
    let (id, mut first) = start(&m, spec("powershell.exe", &["-NoLogo", "-NoProfile"]));
    m.write(id, b"Write-Output ('kaava-' + 'replay')\r").unwrap();
    first.until_contains("kaava-replay").await;
    m.detach(id, first.att.subscriber);
    drop(first);

    let second = m.attach(id).unwrap();
    assert!(String::from_utf8_lossy(second.snapshot()).contains("kaava-replay"));
    m.kill(id).unwrap();
}

#[test]
fn unknown_session_is_an_error() {
    let m = SessionManager::new(1024);
    assert!(m.attach(999).is_err());
    assert!(m.write(999, b"x").is_err());
    assert!(m.resize(999, 80, 24).is_err());
    assert!(m.kill(999).is_err());
}

/// Closing a tab must let the program clean up (Claude shuts down the MCP servers it started), as
/// Windows Terminal does: ClosePseudoConsole delivers CTRL_CLOSE_EVENT; TerminateProcess would not.
#[tokio::test]
async fn kill_closes_the_console_so_the_program_can_shut_down_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("closed");
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(&m, ctrl_close_helper("graceful", &marker));
    c.until_contains("ready").await;
    m.kill(id).unwrap();
    let (_, code) = c.until_exit(T).await;
    assert!(marker.exists(), "program was not sent CTRL_CLOSE_EVENT before it ended");
    assert_eq!(code, Some(42), "program did not end through its own close handler");
}

#[tokio::test]
async fn kill_terminates_a_program_that_ignores_the_close_after_the_grace_period_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("closed");
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(&m, ctrl_close_helper("ignore", &marker));
    c.until_contains("ready").await;
    let t0 = Instant::now();
    m.kill(id).unwrap();
    assert!(t0.elapsed() < Duration::from_millis(500), "kill blocked its caller for {:?}", t0.elapsed());
    let (_, code) = c.until_exit(CLOSE_GRACE + Duration::from_secs(10)).await;
    let took = t0.elapsed();
    assert!(marker.exists(), "the close was never delivered");
    assert_eq!(code, TERMINATED, "not ended by the TerminateProcess fallback");
    assert!(took >= CLOSE_GRACE - Duration::from_millis(200), "terminated before the grace period ended: {took:?}");
    assert!(took < CLOSE_GRACE + Duration::from_secs(2), "Exited came {took:?} after kill");
}

/// Supervisor stop: every session gets the close at once, so stopping costs one grace period, not
/// one per session; programs that hang are terminated, those that exit are not waited for.
#[tokio::test]
async fn kill_all_closes_every_session_in_parallel_then_terminates_stragglers() {
    let dir = tempfile::tempdir().unwrap();
    let m = Mgr::new(1 << 20);
    let mut sessions = Vec::new();
    for (i, mode) in ["ignore", "ignore", "ignore", "graceful"].into_iter().enumerate() {
        let marker = dir.path().join(format!("closed-{i}"));
        let (_, mut c) = start(&m, ctrl_close_helper(mode, &marker));
        c.until_contains("ready").await;
        sessions.push((mode, marker, c));
    }
    let t0 = Instant::now();
    m.kill_all();
    let took = t0.elapsed();
    assert!(took >= CLOSE_GRACE - Duration::from_millis(200), "stragglers were not given the grace period: {took:?}");
    assert!(took < CLOSE_GRACE + Duration::from_secs(2), "kill_all took {took:?}; sessions were not closed in parallel");
    for (mode, marker, c) in &mut sessions {
        let (_, code) = c.until_exit(Duration::from_secs(5)).await;
        assert!(marker.exists(), "{mode} session was not sent the close");
        let expected = if *mode == "graceful" { Some(42) } else { TERMINATED };
        assert_eq!(code, expected, "{mode} session");
    }
}

/// The supervisor's stop is Kaava's own end of every session: each exit it causes says so
/// (`killed`, as the trigger feed knows it), and an exit of the program's own, before, does not.
#[tokio::test]
async fn the_stops_exits_are_marked_killed_and_a_programs_own_is_not() {
    let m = Mgr::new(1 << 20);
    let (_, mut own) = start(&m, spec("cmd.exe", &["/c", "exit 5"]));
    assert_eq!(own.until_exit_killed(T).await, (Some(5), false), "its own exit");
    let (_, mut ended) = start(&m, spec("cmd.exe", &["/c", "echo ready & ping -n 30 127.0.0.1 >nul"]));
    ended.until_contains("ready").await;
    m.kill_all();
    let (_, killed) = ended.until_exit_killed(T).await;
    assert!(killed, "the stop's exit was not marked");
}

/// A session's event channel ends once it has exited, so a forwarding loop
/// (`while let Some(ev) = events.recv().await`) finishes; attaching afterwards ends at once too.
#[tokio::test]
async fn event_channels_close_after_exit() {
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(&m, spec("cmd.exe", &["/c", "echo done"]));
    c.until_exit(T).await;
    assert!(matches!(timeout(T, c.att.events.recv()).await, Ok(None)), "live subscriber's channel still open after Exited");
    let mut late = m.attach(id).unwrap();
    assert!(!late.info.alive);
    assert!(matches!(timeout(T, late.events.recv()).await, Ok(None)), "channel of an attach after exit never closes");
}

/// The session is registered before its process starts (so the first byte has somewhere to go).
/// A kill or write that lands in that window must not be lost or told the session exited.
#[test]
fn kill_and_write_during_startup_are_not_lost() {
    let m = Mgr::new(1 << 20);
    let spawned = AtomicBool::new(false);
    let (landed_in_window, write_error) = std::thread::scope(|scope| {
        let spinner = scope.spawn(|| {
            // A fresh manager's first session is 1. Spin until it is registered.
            let deadline = Instant::now() + T;
            let write_error = loop {
                assert!(Instant::now() < deadline, "session never appeared");
                match m.write(1, b"") {
                    Err(e) if e.to_string().contains("no session") => continue,
                    Err(e) => break Some(e.to_string()),
                    Ok(()) => break None,
                }
            };
            m.kill(1).expect("kill during startup");
            (!spawned.load(Ordering::SeqCst), write_error)
        });
        m.spawn(Program::Shell, spec("cmd.exe", &[])).expect("spawn");
        spawned.store(true, Ordering::SeqCst);
        spinner.join().unwrap()
    });
    assert!(landed_in_window, "kill landed after spawn returned; the test did not exercise the startup window");
    if let Some(e) = write_error {
        assert!(!e.contains("exited"), "write during startup claimed the session exited: {e}");
    }
    let mut c = Collector::new(m.attach(1).unwrap());
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let (_, code) = rt.block_on(c.until_exit(T));
    assert!(code.is_some(), "no exit code");
}

/// `send_input` queues for the session's writer thread: ConPTY takes input at about 1 MB/s, so a
/// big paste would otherwise block the caller (a server worker) for seconds. Input stays in order,
/// and errors that can be known up front are still reported to the caller.
#[tokio::test]
async fn send_input_returns_at_once_keeps_order_and_reports_ended_sessions() {
    let m = Mgr::new(1 << 20);
    let (id, mut c) = start(&m, spec("powershell.exe", &["-NoLogo", "-NoProfile"]));
    c.until_contains("PS ").await;

    let cmd = b"Write-Output ('kaava-' + 'queued-in-order')\r";
    for b in cmd {
        m.send_input(id, vec![*b]).unwrap();
    }
    c.until_contains("kaava-queued-in-order").await;

    let t0 = Instant::now();
    m.send_input(id, vec![b'#'; 8 << 20]).unwrap();
    assert!(t0.elapsed() < Duration::from_millis(200), "an 8 MiB send_input blocked for {:?}", t0.elapsed());

    m.kill(id).unwrap();
    c.until_exit(T).await;
    let err = m.send_input(id, b"x".to_vec()).unwrap_err().to_string();
    assert!(err.contains("exited"), "{err}");
    assert!(m.send_input(999, b"x".to_vec()).unwrap_err().to_string().contains("no session"));
}

// ---- Kaava's own pseudoconsole (docs/research/2026-11-24-platform-optimization.md §2, §5) ----

/// The bundled OpenConsole started for a console of exactly `cols` x `rows`: its command line,
/// which carries the flags it was created with (`--inheritcursor`, `--textMeasurement ...`).
fn open_console_command_line(cols: u16, rows: u16) -> String {
    let size = format!("--width {cols} --height {rows} ");
    let found: Vec<String> = common::live_children()
        .into_iter()
        .filter(|(_, name)| name.eq_ignore_ascii_case("OpenConsole.exe"))
        .filter_map(|(pid, _)| common::command_line(pid))
        .filter(|line| line.contains(&size))
        .collect();
    assert_eq!(found.len(), 1, "OpenConsoles at {cols}x{rows}: {found:?}");
    found.into_iter().next().unwrap()
}

/// What a session's console is created with, as Windows Terminal 1.25 creates a tab's: a new
/// session does not inherit the cursor (portable-pty passed 0x7, inherit-cursor and two bits 1.25
/// ignores, to every session), a restored one does, and both measure text in wcswidth.
#[tokio::test]
async fn new_and_restored_sessions_get_their_own_conpty_flags() {
    let m = Mgr::new(1 << 20);
    let mut new = spec("cmd.exe", &["/k", "echo kaava-new-session"]);
    (new.cols, new.rows) = (97, 31);
    let mut restored = spec("cmd.exe", &["/k", "echo kaava-restored-session"]);
    (restored.cols, restored.rows, restored.restored) = (98, 32, Some((1, 1)));
    let (a, mut ca) = start(&m, new);
    let (b, mut cb) = start(&m, restored);
    ca.until_contains("kaava-new-session").await;
    cb.until_contains("kaava-restored-session").await;
    let (new_line, restored_line) = (open_console_command_line(97, 31), open_console_command_line(98, 32));
    m.kill(a).unwrap();
    m.kill(b).unwrap();
    assert!(!new_line.contains("--inheritcursor"), "a new session inherits the cursor: {new_line}");
    assert!(restored_line.contains("--inheritcursor "), "a restored session does not inherit the cursor: {restored_line}");
    for line in [&new_line, &restored_line] {
        assert!(line.contains("--textMeasurement wcswidth "), "not wcswidth: {line}");
        assert!(!line.contains("--ambiguousIsWide"), "{line}");
    }
}

/// Without inherit-cursor the console asks nothing at startup, so a new session's first cursor
/// query is its program's, and must reach the terminal (the engine answers it with the real
/// position). Had the startup filter still looked for the console's `ESC[6n`, it would have taken
/// the program's and answered `1;1` itself.
#[test]
fn a_new_sessions_first_cursor_query_is_its_programs_and_goes_to_the_terminal() {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
    let (tx, rx) = std::sync::mpsc::channel();
    let s = spec(env!("CARGO_BIN_EXE_kaava-test-cpr"), &["--prefix", "abc", "--count", "1", "--every-ms", "0"]);
    let h = pty::spawn(&s, move |b| drop(tx.send(b.to_vec())), |_| {}).expect("spawn");
    let mut out = Vec::new();
    while !out.windows(4).any(|w| w == b"\x1b[6n") {
        out.extend(rx.recv_timeout(T).unwrap_or_else(|_| panic!("the program's query never came: {:?}", String::from_utf8_lossy(&out))));
    }
    // As the session's terminal: the cursor is after "abc".
    h.write(b"\x1b[1;4R").unwrap();
    while !String::from_utf8_lossy(&out).contains(" ms ") || !String::from_utf8_lossy(&out).ends_with("\r\n") {
        out.extend(rx.recv_timeout(T).unwrap_or_else(|_| panic!("no report from the program: {:?}", String::from_utf8_lossy(&out))));
    }
    pty::kill_all(&[&h]);
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains(" ms 1;4"), "the program got another reply than the terminal's: {text:?}");
}

/// The reads a flood comes back in. The console writes once per line the program writes; read as
/// they came, that was a read per line (61 000 a second under the loadgen flood), and never more
/// than the old 4 KiB pipe held. Paced, the lines collect in the 128 KiB pipe between reads.
///
/// What a paced read holds is what the flood wrote in the pacer's interval (2 ms, `READ_INTERVAL`
/// in src/pty.rs), so the bar is set by the flood's own rate as this run saw it: half of an
/// interval's worth (the reads after each wait for output come unpaced, `FLOOD_AFTER` of them),
/// at most the 6 KiB it was when this only ran on a quiet machine. A loaded machine lets the
/// console write less, so less collects between reads; it ran 200 000 lines in 41 s once, about
/// 650 bytes an interval. A reader that read each line as it came gets a line or two a read (66
/// bytes and up) at any rate, under either bar.
#[test]
fn a_flood_comes_back_in_large_reads() {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
    const LINES: usize = 100_000;
    const READ_INTERVAL: Duration = Duration::from_millis(2);
    let (tx, rx) = std::sync::mpsc::channel::<(Instant, usize)>();
    let (exit_tx, exit_rx) = std::sync::mpsc::channel();
    let on_output = move |b: &[u8]| {
        let _ = tx.send((Instant::now(), b.len()));
    };
    let on_exit = move |c| {
        let _ = exit_tx.send(c);
    };
    let h = pty::spawn(&spec(env!("CARGO_BIN_EXE_kaava-test-flood"), &[&LINES.to_string()]), on_output, on_exit).expect("spawn");
    assert_eq!(exit_rx.recv_timeout(Duration::from_secs(300)).expect("the flood did not end"), Some(0));
    drop(h);
    let reads: Vec<(Instant, usize)> = rx.iter().collect();
    let total: usize = reads.iter().map(|r| r.1).sum();
    // Every line is at least 66 bytes ("kaava-flood 0000000001 ...\r\n"), so this was all of it.
    assert!(total >= LINES * 66, "only {total} bytes");
    let average = total / reads.len();
    let took = reads.last().unwrap().0 - reads[0].0;
    let per_interval = total as f64 * READ_INTERVAL.as_secs_f64() / took.as_secs_f64().max(1e-3);
    let bar = (6 * 1024).min((per_interval / 2.0) as usize);
    println!("{} reads, {total} bytes in {took:?} ({per_interval:.0} bytes per interval), {average} bytes a read, bar {bar}", reads.len());
    // Above anything the old 4 KiB pipe could give (one line more than its quota at most), when
    // the flood is that fast.
    assert!(average >= bar, "{} reads of {average} bytes on average for {total} bytes in {took:?}: under {bar}", reads.len());
}

/// Nothing of the supervisor's reaches a session's program but its console: an inheritable handle
/// the supervisor holds (any library may create one) is not inherited. Here the write end of a
/// pipe: once the test closes its own copy, the read end sees the end of the pipe at once, unless
/// the program holds a copy too.
#[tokio::test]
async fn no_handle_of_the_supervisor_leaks_into_a_sessions_program() {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_BROKEN_PIPE, HANDLE},
        Security::SECURITY_ATTRIBUTES,
        Storage::FileSystem::ReadFile,
        System::Pipes::CreatePipe,
    };
    let dir = tempfile::tempdir().unwrap();
    let m = Mgr::new(1 << 20);
    let (mut r, mut w): (HANDLE, HANDLE) = (std::ptr::null_mut(), std::ptr::null_mut());
    let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: std::ptr::null_mut(), bInheritHandle: 1 };
    // SAFETY: out pointers to locals; both ends inheritable.
    assert_ne!(unsafe { CreatePipe(&mut r, &mut w, &sa, 0) }, 0);
    // SAFETY: just created, owned by nothing else.
    let (r, w) = unsafe { (OwnedHandle::from_raw_handle(r), OwnedHandle::from_raw_handle(w)) };
    let (id, mut c) = start(&m, ctrl_close_helper("graceful", &dir.path().join("closed")));
    c.until_contains("ready").await;
    drop(w);
    let reader = std::thread::spawn(move || {
        let mut b = [0u8; 1];
        let mut n = 0u32;
        // SAFETY: a valid handle and buffer for a synchronous read.
        let ok = unsafe { ReadFile(r.as_raw_handle(), b.as_mut_ptr(), 1, &mut n, std::ptr::null_mut()) } != 0;
        (ok, std::io::Error::last_os_error().raw_os_error())
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !reader.is_finished() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let leaked = !reader.is_finished();
    m.kill(id).unwrap();
    c.until_exit(T).await;
    assert!(!leaked, "the program holds the supervisor's inheritable pipe handle");
    assert_eq!(reader.join().unwrap(), (false, Some(ERROR_BROKEN_PIPE as i32)));
}

/// A program's exit code reaches `Exited` whole: all 32 bits.
#[tokio::test]
async fn an_exit_code_with_every_bit_set_is_reported_whole() {
    let m = Mgr::new(1 << 20);
    let (_, mut c) = start(&m, spec("cmd.exe", &["/c", "exit -1"]));
    assert_eq!(c.until_exit(T).await.1, Some(u32::MAX));
}

/// Closing a console whose program is still running ends the session at the pty layer: `on_exit`
/// comes once the program has gone (through its CTRL_CLOSE_EVENT handler), and the reader drains
/// and stops (its sender is dropped), with no output after the exit.
#[test]
fn closing_a_running_program_ends_its_reader_and_reports_the_exit() {
    kaava_supervisor::dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"));
    enum Msg {
        Out(Vec<u8>),
        Exit(Option<u32>),
    }
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("closed");
    let (tx, rx) = std::sync::mpsc::channel();
    let exit_tx = tx.clone();
    let h = pty::spawn(&ctrl_close_helper("graceful", &marker), move |b| drop(tx.send(Msg::Out(b.to_vec()))), move |c| {
        drop(exit_tx.send(Msg::Exit(c)))
    })
    .expect("spawn");
    let mut out = String::new();
    while !out.contains("ready") {
        match rx.recv_timeout(T).expect("no ready") {
            Msg::Out(b) => out.push_str(&String::from_utf8_lossy(&b)),
            Msg::Exit(c) => panic!("exited ({c:?}) before it was closed"),
        }
    }
    let t0 = Instant::now();
    h.kill().unwrap();
    let code = loop {
        match rx.recv_timeout(T).expect("no exit after the close") {
            Msg::Out(_) => {}
            Msg::Exit(c) => break c,
        }
    };
    assert_eq!(code, Some(42), "not ended by its own close handler");
    assert!(marker.exists());
    assert!(t0.elapsed() < CLOSE_GRACE, "the close took {:?}", t0.elapsed());
    drop(h);
    match rx.recv_timeout(T) {
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {}
        Ok(Msg::Out(b)) => panic!("output after exit: {:?}", String::from_utf8_lossy(&b)),
        Ok(Msg::Exit(_)) => panic!("exit reported twice"),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("the reader thread did not finish"),
    }
}

/// The program starts in the session's directory (not the supervisor's, nor the profile's).
#[tokio::test]
async fn the_program_starts_in_the_sessions_directory() {
    let dir = tempfile::tempdir().unwrap();
    let m = Mgr::new(1 << 20);
    let mut s = spec("cmd.exe", &["/c", "echo cwd=%CD%=end"]);
    s.cwd = dir.path().to_path_buf();
    let (_, mut c) = start(&m, s);
    let (out, _) = c.until_exit(T).await;
    let flat: String = out.chars().filter(|ch| !ch.is_control()).collect::<String>().replace("\x1b", "");
    let want = format!("cwd={}=end", dir.path().display());
    assert!(out.contains(&want) || flat.contains(&want), "not started in {}: {out:?}", dir.path().display());
}

/// P12 (the adapters plan, Task B2): the environment block, which may hold a profile's key, is
/// zeroed once `CreateProcessW` has copied it, and the child still gets the key.
#[test]
fn the_environment_block_is_zeroed_after_the_spawn_and_the_child_still_has_it() {
    bundled_conpty();
    let before = kaava_supervisor::conpty::BLOCKS_ZEROED.load(Ordering::SeqCst);
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    env.push(("KAAVATEST_BLOCK_KEY".into(), "sk-block-MARKER-24680".into()));
    let mut s = spec(r"C:\Windows\System32\cmd.exe", &["/c", "echo k=%KAAVATEST_BLOCK_KEY%=k"]);
    s.env = Some(env);
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
    let _h = pty::spawn(&s, move |b| drop(tx.send(b.to_vec())), move |_| {
        let _ = done_tx.send(());
    }).expect("spawn");
    assert!(kaava_supervisor::conpty::BLOCKS_ZEROED.load(Ordering::SeqCst) > before, "the block was not zeroed");
    done_rx.recv_timeout(T).expect("cmd exited");
    let out: Vec<u8> = rx.try_iter().flatten().collect();
    assert!(String::from_utf8_lossy(&out).contains("k=sk-block-MARKER-24680=k"), "the child lost its environment");
}
