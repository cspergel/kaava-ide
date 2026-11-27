use std::{
    fmt,
    os::windows::io::{AsRawHandle, OwnedHandle, RawHandle},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};

use crate::{
    conpty::{self, Command, PseudoConsole},
    environment::EnvVars,
};

#[derive(Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
    /// `Some`: the exact environment (normal sessions — built by `spawn_spec`).
    /// `None` (tests only): the supervisor's own process environment.
    pub env: Option<EnvVars>,
    /// A session reopened into a terminal that already shows its text (a restored shell continued,
    /// `SessionManager::reopen`): the terminal's cursor, row and column from 1. Its console then
    /// starts there, as a restored Windows Terminal tab does ([`conpty::session_flags`]), and its
    /// cursor request is answered with it. `None`: a new session, in an empty terminal.
    pub restored: Option<(u16, u16)>,
}

/// A spec's environment may hold a profile's key (the adapters plan, AP9): its values are zeroed
/// when the spec goes, so no copy outlives the spawn in freed memory.
impl Drop for SpawnSpec {
    fn drop(&mut self) {
        if let Some(env) = self.env.as_mut() {
            crate::environment::zero_env(env);
        }
    }
}

/// Prints variable names only: session environments carry user secrets (API keys, tokens), and a
/// spec may end up in supervisor.log or a test failure message.
impl fmt::Debug for SpawnSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env_names: Option<Vec<_>> = self.env.as_ref().map(|e| e.iter().map(|(k, _)| k).collect());
        f.debug_struct("SpawnSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("env", &env_names)
            .field("restored", &self.restored)
            .finish()
    }
}

/// How long a closed session's program gets to handle CTRL_CLOSE_EVENT and exit by itself before
/// it is terminated.
pub const CLOSE_GRACE: Duration = Duration::from_secs(3);
/// How long to wait for a terminated process to be gone (TerminateProcess only starts it).
const TERMINATE_WAIT: Duration = Duration::from_secs(1);

/// A running session's pseudoconsole and process.
///
/// Dropping the last reference while the console is still here calls ClosePseudoConsole, which
/// (under the inbox conhost) can block until the reader thread has drained the host's final
/// output — and the session manager's reader callback takes its `sessions` lock. So the last
/// reference must never be dropped with that lock held. (In practice the console is always gone by
/// then: the waiter takes it before `on_exit` runs and `kill` takes it first thing — but the
/// session manager still releases its reference outside the lock.)
pub struct PtyHandles {
    console: Arc<Mutex<Option<PseudoConsole>>>,
    writer: Arc<Mutex<conpty::Writer>>,
    process: Arc<Process>,
    kill_started: AtomicBool,
}

impl PtyHandles {
    /// The child's process id and creation time (FILETIME ticks): what Claude Code writes in its
    /// pid file as `pid` and `procStart`, so the agent link can tell the tab's own file from a stale
    /// one of a process that had the same id (Phase 1 plan, Task 10).
    pub fn child(&self) -> Option<(u32, u64)> {
        self.process.identity()
    }

    pub fn write(&self, data: &[u8]) -> Result<()> {
        self.writer.lock().unwrap().write_all(data)?;
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let guard = self.console.lock().unwrap();
        let console = guard.as_ref().ok_or_else(|| anyhow!("session is closing or has exited"))?;
        Ok(console.resize(cols, rows)?)
    }

    /// Ends the session the way closing a Windows Terminal tab does, without blocking the caller:
    /// closes the pseudoconsole, which sends the program CTRL_CLOSE_EVENT so it can clean up (Claude
    /// stops the MCP servers it started), and terminates the process if it is still running
    /// [`CLOSE_GRACE`] later. `on_exit` reports when it is over. Repeated calls do nothing.
    pub fn kill(&self) -> Result<()> {
        if self.kill_started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.close_console();
        let process = Arc::clone(&self.process);
        match std::thread::Builder::new()
            .name("pty-kill".into())
            .spawn(move || process.terminate_unless_exited_within(CLOSE_GRACE))
        {
            Ok(_) => Ok(()),
            // No thread to wait on: a hard kill now beats leaving the process running.
            Err(_) => self.process.terminate().context("failed to kill process"),
        }
    }

    /// Starts closing the pseudoconsole and returns at once.
    ///
    /// ClosePseudoConsole can block until conhost has finished (it may wait for its last output to
    /// be read), so the close runs on a thread of its own while the reader keeps draining.
    fn close_console(&self) {
        let console = self.console.lock().unwrap().take();
        if let Some(console) = console {
            // If no thread can be started, the closure (and so the console) is dropped right here:
            // still a close, just a blocking one.
            let _ = std::thread::Builder::new().name("pty-close".into()).spawn(move || drop(console));
        }
    }
}

/// Ends many sessions at once (supervisor stop): closes every pseudoconsole, gives the programs one
/// shared [`CLOSE_GRACE`] to exit, then terminates the rest. Blocks for at most about that long,
/// and returns as soon as every process has exited.
pub fn kill_all(sessions: &[&PtyHandles]) {
    for s in sessions {
        s.kill_started.store(true, Ordering::SeqCst);
        s.close_console();
    }
    let deadline = Instant::now() + CLOSE_GRACE;
    for s in sessions {
        s.process.terminate_unless_exited_within(deadline.saturating_duration_since(Instant::now()));
    }
}

/// The child process.
struct Process(OwnedHandle);

impl Process {
    /// Its id and creation time, FILETIME ticks.
    fn identity(&self) -> Option<(u32, u64)> {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetProcessId, GetProcessTimes},
        };
        let (mut created, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        // SAFETY: a valid process handle owned by `self`; four FILETIMEs to write.
        unsafe {
            let pid = GetProcessId(self.0.as_raw_handle());
            if pid == 0 || GetProcessTimes(self.0.as_raw_handle(), &mut created, &mut exited, &mut kernel, &mut user) == 0 {
                return None;
            }
            Some((pid, (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)))
        }
    }

    /// Waits for the process to end; its exit code, if Windows can tell it.
    fn wait_for_exit(&self) -> Option<u32> {
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
        let mut code = 0u32;
        // SAFETY: the handle is a valid process handle owned by `self`.
        unsafe {
            WaitForSingleObject(self.0.as_raw_handle(), INFINITE);
            (GetExitCodeProcess(self.0.as_raw_handle(), &mut code) != 0).then_some(code)
        }
    }

    /// True once the process has exited; waits up to `timeout`.
    fn wait(&self, timeout: Duration) -> bool {
        use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};
        // Below INFINITE (u32::MAX): a timeout that large means "wait forever".
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1).min(u32::MAX - 1);
        // SAFETY: the handle is a valid process handle owned by `self`.
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), ms) == WAIT_OBJECT_0 }
    }

    fn terminate(&self) -> std::io::Result<()> {
        terminate_process(self.0.as_raw_handle())
    }

    fn terminate_unless_exited_within(&self, grace: Duration) {
        if !self.wait(grace) {
            // Nothing to report a failure to: the caller has moved on, and `on_exit` still fires
            // if the process ends some other way.
            let _ = self.terminate();
            self.wait(TERMINATE_WAIT);
        }
    }
}

/// TerminateProcess; a process that has already exited counts as success.
fn terminate_process(h: RawHandle) -> std::io::Result<()> {
    use windows_sys::Win32::{
        Foundation::WAIT_OBJECT_0,
        System::Threading::{TerminateProcess, WaitForSingleObject},
    };
    // SAFETY: callers pass a process handle that stays valid for the duration of the calls.
    if unsafe { TerminateProcess(h, 1) } != 0 {
        return Ok(());
    }
    let err = std::io::Error::last_os_error();
    // Terminating a process that already exited fails with ACCESS_DENIED; that is success here.
    // SAFETY: as above; a zero timeout only polls.
    if unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0 { Ok(()) } else { Err(err) }
}

/// The console host's startup requests, each with the reply the supervisor sends for it.
///
/// - CPR `ESC[6n`: only from a console created with [`conpty::INHERIT_CURSOR`] (a restored
///   session, and every session under the inbox conhost): the host asks where the cursor is, and
///   the child cannot run until a report arrives. A new session's cursor is at the origin when it
///   starts: `ESC[1;1R`; a restored one's is where the terminal's is (`SpawnSpec::restored`). Without the flag the host sends none, so the first CPR is the program's
///   own, which the session's terminal must answer: it is not looked for.
/// - DA1 `ESC[c`: OpenConsole (the bundled host) always asks for the terminal's device attributes
///   (and with `INHERIT_CURSOR` waits for them, up to about a second, before it starts the child).
///   The reply is the one xterm.js gives, `ESC[?1;2c`, with no attribute 28: with 28, OpenConsole
///   would use rectangular area operations (DECCRA), which xterm.js lacks (microsoft/terminal
///   `getset.cpp`).
///
/// The inbox conhost sends only the CPR; OpenConsole sends `ESC[1t ESC[6n ESC[c ESC[?1004h
/// ESC[?9001h`, without the `ESC[6n` for a new session. (`ESC[1t`, de-iconify, asks nothing, and
/// xterm.js ignores it.)
const STARTUP_REQUESTS: [(&[u8], &[u8]); 2] = [(b"\x1b[6n", b"\x1b[1;1R"), (b"\x1b[c", b"\x1b[?1;2c")];
/// The requests are the host's very first output; stop looking (and holding bytes back) after this.
const STARTUP_WINDOW: usize = 4096;

/// Answers the console host's startup requests ([`STARTUP_REQUESTS`]) on the terminal's behalf.
///
/// Sessions must run with no client attached, so the supervisor answers them itself and removes
/// them from the stream: if a client answered too, the host would read the extra reply as input
/// (a second CPR is an F3 keypress, a second DA1 typed text at the app's prompt), and replaying
/// scrollback on every reattach would send another one. Each is answered once; a request split
/// across reads is still found.
struct StartupRequests {
    /// A possible request at the end of the previous chunk, not yet forwarded.
    held: Vec<u8>,
    seen: usize,
    answered: [bool; STARTUP_REQUESTS.len()],
    done: bool,
    /// The cursor report sent for the CPR (the table's is the origin's).
    cursor: Vec<u8>,
}

impl StartupRequests {
    /// For a console created with `flags`: the CPR is looked for only if it inherits the cursor, and
    /// answered with `cursor` (row, column, from 1).
    fn new(flags: u32, cursor: (u16, u16)) -> Self {
        let cpr = flags & conpty::INHERIT_CURSOR != 0;
        let cursor = format!("\x1b[{};{}R", cursor.0.max(1), cursor.1.max(1)).into_bytes();
        Self { held: Vec::new(), seen: 0, answered: [!cpr, false], done: false, cursor }
    }

    /// Appends the bytes of `chunk` to forward to `out`, and the replies to the requests it
    /// completed to `replies`, in the order they were asked.
    fn filter(&mut self, chunk: &[u8], out: &mut Vec<u8>, replies: &mut Vec<u8>) {
        if self.done {
            out.extend_from_slice(chunk);
            return;
        }
        self.seen += chunk.len();
        let mut buf = std::mem::take(&mut self.held);
        buf.extend_from_slice(chunk);
        let mut i = 0;
        'bytes: while i < buf.len() {
            if buf[i] == 0x1b {
                let rest = &buf[i..];
                for (k, (request, reply)) in STARTUP_REQUESTS.iter().enumerate() {
                    if self.answered[k] {
                        continue;
                    }
                    if rest.starts_with(request) {
                        self.answered[k] = true;
                        replies.extend_from_slice(if k == 0 { &self.cursor } else { reply });
                        i += request.len();
                        continue 'bytes;
                    }
                    if request.starts_with(rest) {
                        // The chunk ends partway into a request: wait for the next one.
                        self.held = rest.to_vec();
                        break 'bytes;
                    }
                }
            }
            out.push(buf[i]);
            i += 1;
        }
        if self.answered.iter().all(|&a| a) || self.seen >= STARTUP_WINDOW {
            self.finish(out);
        }
    }

    /// Stops looking and releases any held-back bytes.
    fn finish(&mut self, out: &mut Vec<u8>) {
        out.append(&mut self.held);
        self.done = true;
    }
}

/// Makes processes we start handle Ctrl+C normally.
///
/// "Ignore Ctrl+C" is a per-process attribute that children inherit. The launcher starts the
/// supervisor with `CREATE_NEW_PROCESS_GROUP`, which sets it, so without this every session —
/// Claude included — would silently ignore ^C. Clearing it is what a terminal started from
/// Explorer has by default. Process-wide and idempotent, so it is simply repeated per spawn.
fn enable_ctrl_c_for_children() {
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
    // SAFETY: a null handler with FALSE only clears the process's ignore-Ctrl+C flag.
    unsafe { SetConsoleCtrlHandler(None, 0) };
}

/// How a reader that keeps finding output waiting paces its reads.
///
/// OpenConsole writes once per console write of the program (a line, for a test runner or the
/// loadgen flood), and a read waiting on the pipe returns with each write: 61 000 reads a second
/// under the loadgen flood, each a wakeup and a pass through the session. So once reads keep
/// coming back at once ([`FLOOD_AFTER`] in a row, each within [`BUSY_WITHIN`] of being issued),
/// the next read is issued no sooner than [`READ_INTERVAL`] after the last one: the lines collect
/// in the pipe meanwhile (a 128 KiB quota, so the program does not block on it) and come back as
/// one read. A read that had to wait for its output (the first after a quiet moment: a
/// keystroke's echo) resets this, and one after a read of [`LARGE_READ`] or more is issued at once.
#[derive(Debug, Default)]
struct Pacer {
    /// Reads in a row that came back within `BUSY_WITHIN`.
    busy: u32,
    last_issued: Option<Instant>,
    last_len: usize,
}

/// See [`Pacer`].
const BUSY_WITHIN: Duration = Duration::from_millis(1);
/// See [`Pacer`].
const FLOOD_AFTER: u32 = 8;
/// See [`Pacer`].
const READ_INTERVAL: Duration = Duration::from_millis(2);
/// See [`Pacer`].
const LARGE_READ: usize = READ_BUFFER / 2;
/// The reader's buffer: as much as the pipe holds.
const READ_BUFFER: usize = conpty::PIPE_QUOTA as usize;

impl Pacer {
    /// When the next read may be issued: `None` for at once.
    fn next_read_at(&self) -> Option<Instant> {
        let flooding = self.busy >= FLOOD_AFTER && self.last_len < LARGE_READ;
        self.last_issued.filter(|_| flooding).map(|t| t + READ_INTERVAL)
    }

    /// A read issued at `issued` came back at `returned` with `len` bytes.
    fn record(&mut self, issued: Instant, returned: Instant, len: usize) {
        let waited = returned.saturating_duration_since(issued);
        self.busy = if waited < BUSY_WITHIN { self.busy.saturating_add(1) } else { 0 };
        self.last_issued = Some(issued);
        self.last_len = len;
    }
}

/// Starts `spec` in a new pseudoconsole. `on_output` runs on a reader thread for every chunk;
/// `on_exit` runs exactly once, only after the reader has drained all output.
pub fn spawn<O, E>(spec: &SpawnSpec, on_output: O, on_exit: E) -> Result<PtyHandles>
where
    O: FnMut(&[u8]) + Send + 'static,
    E: FnOnce(Option<u32>) + Send + 'static,
{
    let host = crate::dll_search::load_conpty().context("restrict DLL search path")?;
    spawn_with_flags(spec, conpty::session_flags(host, spec.restored.is_some()), on_output, on_exit)
}

/// [`spawn`] with the pseudoconsole's flags given, for probes and tests of the flags themselves.
#[doc(hidden)]
pub fn spawn_with_flags<O, E>(spec: &SpawnSpec, flags: u32, mut on_output: O, on_exit: E) -> Result<PtyHandles>
where
    O: FnMut(&[u8]) + Send + 'static,
    E: FnOnce(Option<u32>) + Send + 'static,
{
    // Before the first pseudoconsole: the bundle is loaded by full path, never searched for.
    crate::dll_search::load_conpty().context("restrict DLL search path")?;
    enable_ctrl_c_for_children();
    let mut cmd = Command::new(&spec.program);
    for a in &spec.args {
        cmd.arg(a);
    }
    cmd.cwd(&spec.cwd);
    if let Some(env) = &spec.env {
        cmd.env_clear();
        for (k, v) in env {
            cmd.env(k, v);
        }
    }
    // No TERM: Windows Terminal doesn't set it, and setting it changes Git-for-Windows tools (less, vim).
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "kaava");
    cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    // Everything fallible that does not need the child comes first, so fewer failures leave a
    // started child behind.
    let (console, mut reader, writer) = PseudoConsole::open(spec.cols, spec.rows, flags).context("create pseudoconsole")?;
    let cancel_reads = reader.canceller();
    let writer = Arc::new(Mutex::new(writer));
    let process = console.spawn(&cmd).with_context(|| format!("failed to start {}", spec.program.display()))?;

    // The child is running. Until the waiter thread owns it, every failure must terminate it, or it
    // would run on with nobody waiting for it.
    let process = Arc::new(Process(process));
    let console = Arc::new(Mutex::new(Some(console)));

    let (drained_tx, drained_rx) = mpsc::channel::<()>();
    // Only for answering the startup requests; released as soon as those are settled.
    let mut answer = Some(Arc::clone(&writer));
    let cursor = spec.restored.unwrap_or((1, 1));
    let reader_thread = std::thread::Builder::new().name("pty-reader".into()).spawn(move || {
        let mut buf = vec![0u8; READ_BUFFER];
        let mut startup = StartupRequests::new(flags, cursor);
        let (mut filtered, mut replies) = (Vec::new(), Vec::new());
        let mut pacer = Pacer::default();
        loop {
            if let Some(wait) = pacer.next_read_at().and_then(|at| at.checked_duration_since(Instant::now())) {
                std::thread::sleep(wait);
            }
            let issued = Instant::now();
            match reader.read(&mut buf) {
                Ok(0) => break,
                // Hot path once the startup requests are handled: the read buffer goes straight out.
                Ok(n) if startup.done => {
                    pacer.record(issued, Instant::now(), n);
                    on_output(&buf[..n]);
                }
                Ok(n) => {
                    pacer.record(issued, Instant::now(), n);
                    filtered.clear();
                    replies.clear();
                    startup.filter(&buf[..n], &mut filtered, &mut replies);
                    if !replies.is_empty()
                        && let Some(answer) = &answer
                    {
                        let _ = answer.lock().unwrap().write_all(&replies);
                    }
                    if startup.done {
                        answer = None;
                    }
                    if !filtered.is_empty() {
                        on_output(&filtered);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        filtered.clear();
        startup.finish(&mut filtered);
        if !filtered.is_empty() {
            on_output(&filtered);
        }
        let _ = drained_tx.send(());
    });
    if let Err(e) = reader_thread {
        let _ = process.terminate();
        return Err(anyhow::Error::from(e).context("start pty reader thread"));
    }

    let console_for_waiter = Arc::clone(&console);
    let process_for_waiter = Arc::clone(&process);
    let waiter_thread = std::thread::Builder::new().name("pty-waiter".into()).spawn(move || {
        let code = process_for_waiter.wait_for_exit();
        // Closing the pseudoconsole makes ConPTY flush and the reader hit EOF. Taken out of the mutex
        // before the drop, and no other lock is held here: the close may wait on the reader.
        let closed = console_for_waiter.lock().unwrap().take();
        drop(closed);
        // Bounded so a misbehaving pipe can never swallow the exit event; a read still blocked
        // then is cancelled, so the reader thread ends too.
        if drained_rx.recv_timeout(Duration::from_secs(3)).is_err() {
            cancel_reads.cancel();
        }
        on_exit(code);
    });
    if let Err(e) = waiter_thread {
        let _ = process.terminate();
        return Err(anyhow::Error::from(e).context("start pty waiter thread"));
    }

    Ok(PtyHandles { console, writer, process, kill_started: AtomicBool::new(false) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn debug_output_hides_environment_values() {
        let spec = SpawnSpec {
            program: PathBuf::from(r"C:\x\pwsh.exe"),
            args: vec![],
            cwd: PathBuf::from(r"C:\"),
            cols: 80,
            rows: 24,
            env: Some(vec![(OsString::from("SECRET_TOKEN"), OsString::from("hunter2"))]),
            restored: None,
        };
        let shown = format!("{spec:?}");
        assert!(shown.contains("SECRET_TOKEN") && shown.contains("pwsh.exe"), "{shown}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }

    /// (forwarded bytes, replies) of one chunk.
    type Filtered = (Vec<u8>, Vec<u8>);

    /// Feeds `chunks` through one filter; returns what it made of each chunk, and whether the
    /// filter is done after each.
    fn run(chunks: &[&[u8]]) -> (Vec<Filtered>, Vec<bool>) {
        run_with(conpty::INHERIT_CURSOR, chunks)
    }

    fn run_with(flags: u32, chunks: &[&[u8]]) -> (Vec<Filtered>, Vec<bool>) {
        let mut f = StartupRequests::new(flags, (1, 1));
        let mut done = Vec::new();
        let out = chunks
            .iter()
            .map(|c| {
                let (mut out, mut replies) = (Vec::new(), Vec::new());
                f.filter(c, &mut out, &mut replies);
                done.push(f.done);
                (out, replies)
            })
            .collect();
        (out, done)
    }

    fn pair(out: &[u8], replies: &[u8]) -> (Vec<u8>, Vec<u8>) {
        (out.to_vec(), replies.to_vec())
    }

    /// What the bundled OpenConsole opens every session with (captured from 1.25.261109001).
    #[test]
    fn answers_and_strips_openconsoles_startup_requests() {
        let (out, done) = run(&[b"\x1b[1t\x1b[6n\x1b[c\x1b[?1004h\x1b[?9001h", b"PS C:\\> "]);
        assert_eq!(out, vec![pair(b"\x1b[1t\x1b[?1004h\x1b[?9001h", b"\x1b[1;1R\x1b[?1;2c"), pair(b"PS C:\\> ", b"")]);
        assert_eq!(done, vec![true, true], "still looking after both were answered");
    }

    /// The inbox conhost asks only for the cursor; nothing is held back waiting for a DA1 request.
    #[test]
    fn the_inbox_hosts_lone_cursor_request_is_answered_and_the_rest_flows() {
        let (out, done) = run(&[b"\x1b[?9001h\x1b[?1004h\x1b[6n", b"PS C:\\> "]);
        assert_eq!(out, vec![pair(b"\x1b[?9001h\x1b[?1004h", b"\x1b[1;1R"), pair(b"PS C:\\> ", b"")]);
        assert_eq!(done, vec![false, false]);
    }

    /// A restored session's console starts where the terminal's cursor is: its CPR gets that.
    #[test]
    fn a_restored_consoles_cursor_request_gets_the_terminals_cursor() {
        let mut f = StartupRequests::new(conpty::INHERIT_CURSOR, (12, 5));
        let (mut out, mut replies) = (Vec::new(), Vec::new());
        f.filter(b"\x1b[6n\x1b[c", &mut out, &mut replies);
        assert_eq!(replies, b"\x1b[12;5R\x1b[?1;2c");
    }

    #[test]
    fn requests_in_either_order_are_answered_in_the_order_asked() {
        let (out, _) = run(&[b"\x1b[c\x1b[6n"]);
        assert_eq!(out, vec![pair(b"", b"\x1b[?1;2c\x1b[1;1R")]);
    }

    #[test]
    fn finds_requests_split_across_chunks_without_losing_bytes() {
        let (out, done) = run(&[b"ab\x1b", b"[6", b"n\x1b[", b"cxy"]);
        assert_eq!(out, vec![pair(b"ab", b""), pair(b"", b""), pair(b"", b"\x1b[1;1R"), pair(b"xy", b"\x1b[?1;2c")]);
        assert_eq!(done, vec![false, false, false, true]);
    }

    #[test]
    fn a_partial_match_that_fails_is_forwarded_unchanged() {
        // ESC [ 6 followed by something other than `n`, ESC [ 0 c (not the startup request), then
        // a real request after a repeated ESC.
        let (out, _) = run(&[b"\x1b[6", b"x\x1b[0c\x1b\x1b[6n!"]);
        assert_eq!(out.iter().map(|(o, _)| o.clone()).collect::<Vec<_>>().concat(), b"\x1b[6x\x1b[0c\x1b!");
        assert_eq!(out[1].1, b"\x1b[1;1R");
    }

    #[test]
    fn each_request_is_answered_once_and_later_ones_pass_through() {
        let (out, _) = run(&[b"\x1b[6n", b"\x1b[6n\x1b[c", b"\x1b[c\x1b[6n"]);
        assert_eq!(out, vec![pair(b"", b"\x1b[1;1R"), pair(b"\x1b[6n", b"\x1b[?1;2c"), pair(b"\x1b[c\x1b[6n", b"")]);
    }

    #[test]
    fn gives_up_after_the_startup_window_and_releases_held_bytes() {
        let mut first = vec![b'.'; STARTUP_WINDOW - 1];
        first.push(0x1b); // a held-back ESC right at the window edge
        let (out, done) = run(&[&first, b"[6n"]);
        assert_eq!(out, vec![pair(&first, b""), pair(b"[6n", b"")]);
        assert_eq!(done, vec![true, true]);
    }

    /// A new session's console (no inherit-cursor) asks only for the device attributes: a cursor
    /// query after that is the program's, and passes through for the terminal to answer.
    #[test]
    fn a_new_sessions_console_is_answered_only_its_device_attributes_request() {
        let flags = conpty::GLYPH_WIDTH;
        let (out, done) = run_with(flags, &[b"\x1b[1t\x1b[c\x1b[?1004h\x1b[?9001h", b"abc\x1b[6n"]);
        assert_eq!(out, vec![pair(b"\x1b[1t\x1b[?1004h\x1b[?9001h", b"\x1b[?1;2c"), pair(b"abc\x1b[6n", b"")]);
        assert_eq!(done, vec![true, true]);
        // A cursor query before the device attributes one is the program's too.
        let (out, _) = run_with(flags, &[b"\x1b[6n\x1b[c"]);
        assert_eq!(out, vec![pair(b"\x1b[6n", b"\x1b[?1;2c")]);
    }

    /// The reader holds a writer reference only to answer the startup requests; holding it until
    /// EOF would keep the input pipe open after every other handle is gone.
    #[test]
    fn reader_releases_the_writer_once_the_startup_requests_are_answered() {
        // A new session, and a restored one (whose console asks for the cursor too).
        for restored in [None, Some((1, 1))] {
            let spec = SpawnSpec {
                program: PathBuf::from("cmd.exe"),
                args: vec!["/k".into(), "echo kaava-%OS%-started".into()],
                cwd: std::env::temp_dir(),
                cols: 80,
                rows: 24,
                env: None,
                restored,
            };
            let (tx, rx) = mpsc::channel();
            let h = spawn(&spec, move |b| drop(tx.send(b.to_vec())), |_| {}).expect("spawn");
            // A restored session's child runs only once its cursor request is answered, so its
            // output proves the answer was sent; a new session's console asks only for DA1.
            let mut seen = Vec::new();
            while !String::from_utf8_lossy(&seen).contains("kaava-Windows_NT-started") {
                seen.extend(rx.recv_timeout(Duration::from_secs(30)).expect("no output from cmd.exe"));
            }
            let refs = Arc::strong_count(&h.writer);
            kill_all(&[&h]);
            assert_eq!(refs, 1, "restored {restored:?}: the reader thread still holds the writer");
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Feeds `pacer` reads of `len` bytes, each issued when the pacer allows (or at `at` for the
    /// first) and back after `waited`; returns the time the last was issued.
    fn reads(pacer: &mut Pacer, mut at: Instant, n: u32, waited: Duration, len: usize) -> Instant {
        for _ in 0..n {
            at = pacer.next_read_at().map_or(at, |t| t.max(at));
            pacer.record(at, at + waited, len);
            at += waited;
        }
        at
    }

    #[test]
    fn a_session_that_waits_for_its_output_is_read_at_once() {
        let mut p = Pacer::default();
        assert_eq!(p.next_read_at(), None);
        // Keystroke echoes: each read waited for its byte.
        reads(&mut p, Instant::now(), 100, ms(5), 1);
        assert_eq!(p.next_read_at(), None);
        // A short burst (a prompt redrawn in a few writes) is not a flood.
        reads(&mut p, Instant::now(), FLOOD_AFTER - 1, Duration::ZERO, 200);
        assert_eq!(p.next_read_at(), None);
    }

    #[test]
    fn a_flood_is_read_once_per_interval_until_a_read_has_to_wait() {
        let mut p = Pacer::default();
        let t0 = Instant::now();
        let last = reads(&mut p, t0, FLOOD_AFTER, Duration::ZERO, 80);
        let next = p.next_read_at().expect("not paced in a flood");
        assert!(next >= last && next.duration_since(last) <= READ_INTERVAL, "{:?}", next.duration_since(last));
        // Paced reads that still find output waiting stay paced, one interval apart.
        p.record(next, next, 4000);
        assert_eq!(p.next_read_at(), Some(next + READ_INTERVAL));
        // The flood ends: a read waits for its output, and the next one is issued at once.
        let after = next + READ_INTERVAL;
        p.record(after, after + BUSY_WITHIN, 10);
        assert_eq!(p.next_read_at(), None);
    }

    #[test]
    fn a_read_that_fills_half_the_buffer_is_followed_at_once() {
        let mut p = Pacer::default();
        let last = reads(&mut p, Instant::now(), FLOOD_AFTER + 3, Duration::ZERO, 100);
        p.record(last, last, LARGE_READ);
        assert_eq!(p.next_read_at(), None, "the pipe is filling: no wait");
        p.record(last, last, LARGE_READ - 1);
        assert!(p.next_read_at().is_some());
    }
}
