use std::{
    ffi::OsString,
    time::{Duration, Instant},
};

use kaava_ipc::Program;
use kaava_supervisor::{
    pty::{self, SpawnSpec},
    session::{Attachment, Event, SessionManager},
};
use tokio::{sync::mpsc::error::TryRecvError, time::timeout_at};

const T: Duration = Duration::from_secs(30);

fn spec(program: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: std::env::temp_dir(),
        cols: 80,
        rows: 24,
        env: None,
    }
}

/// Kills every session when a test ends, pass or fail, so no shell outlives its test.
struct Mgr(SessionManager);

impl Mgr {
    fn new(scrollback_cap: usize) -> Self {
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
        let buf = String::from_utf8_lossy(&att.snapshot).into_owned();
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
                Ok(Some(Event::Exited(_, code))) => panic!("exited ({code:?}) before {needle:?}; output:\n{}", self.buf),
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
                Ok(Some(Event::Exited(_, code))) => return (self.buf.clone(), code),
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

#[tokio::test]
async fn final_output_arrives_before_exit_event_and_exit_code_zero() {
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

    let mut atts = Vec::new();
    let deadline = Instant::now() + T;
    loop {
        let a = m.attach(id).expect("attach");
        let alive = a.info.alive;
        atts.push(a);
        if !alive {
            break;
        }
        assert!(Instant::now() < deadline, "flood did not finish");
        std::thread::sleep(Duration::from_millis(2)); // pacing between attaches, not an assertion
    }
    let mid_stream = atts.iter().filter(|a| a.info.alive && !a.snapshot.is_empty()).count();
    assert!(mid_stream >= 5, "only {mid_stream} attachments landed mid-stream; the test did not exercise the race");

    let mut streams = Vec::new();
    for a in atts.iter_mut().filter(|a| a.info.alive) {
        let mut bytes = a.snapshot.clone();
        let code = loop {
            match timeout_at(tokio::time::Instant::now() + T, a.events.recv()).await {
                Ok(Some(Event::Output(sid, b))) => {
                    assert_eq!(sid, id);
                    bytes.extend_from_slice(&b);
                }
                Ok(Some(Event::Exited(sid, code))) => {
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

    // Anything still arriving now would be output delivered after the exit event.
    tokio::time::sleep(Duration::from_millis(300)).await;
    for a in &mut atts {
        assert!(matches!(a.events.try_recv(), Err(TryRecvError::Empty)), "event after Exited for subscriber {}", a.subscriber);
    }

    let full = m.attach(id).expect("attach after exit").snapshot;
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
async fn session_gets_exactly_its_environment_plus_kaava_terminal_variables_and_no_term() {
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
    m.write(id, b"'W=' + [Console]::WindowWidth\r").unwrap();
    c.until_contains("W=132").await;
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
    assert!(String::from_utf8_lossy(&second.snapshot).contains("kaava-replay"));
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
