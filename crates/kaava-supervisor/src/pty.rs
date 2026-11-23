use std::{
    fmt,
    io::{Read, Write},
    os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle, RawHandle},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::environment::EnvVars;

#[derive(Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
    /// `Some`: the exact environment (normal sessions — built by `spawn_spec`).
    /// `None` (tests only): portable-pty's default, which on Windows is the supervisor's process
    /// environment overlaid with the HKLM/HKCU registry environment values — not a plain inherit.
    pub env: Option<EnvVars>,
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
            .finish()
    }
}

/// How long a closed session's program gets to handle CTRL_CLOSE_EVENT and exit by itself before
/// it is terminated.
pub const CLOSE_GRACE: Duration = Duration::from_secs(3);
/// How long to wait for a terminated process to be gone (TerminateProcess only starts it).
const TERMINATE_WAIT: Duration = Duration::from_secs(1);

type Master = Box<dyn MasterPty + Send>;

/// A running session's pseudoconsole and process.
///
/// Dropping the last reference while the master is still here calls ClosePseudoConsole, which can
/// block until the reader thread has drained conhost's final output — and the session manager's
/// reader callback takes its `sessions` lock. So the last reference must never be dropped with
/// that lock held. (In practice the master is always gone by then: the waiter takes it before
/// `on_exit` runs and `kill` takes it first thing — but the session manager still releases its
/// reference outside the lock.)
pub struct PtyHandles {
    master: Arc<Mutex<Option<Master>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    process: Arc<Process>,
    kill_started: AtomicBool,
}

impl PtyHandles {
    pub fn write(&self, data: &[u8]) -> Result<()> {
        let mut w = self.writer.lock().unwrap();
        w.write_all(data)?;
        w.flush()?;
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let guard = self.master.lock().unwrap();
        let master = guard.as_ref().ok_or_else(|| anyhow!("session is closing or has exited"))?;
        master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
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
        let master = self.master.lock().unwrap().take();
        if let Some(master) = master {
            // If no thread can be started, the closure (and so the master) is dropped right here:
            // still a close, just a blocking one.
            let _ = std::thread::Builder::new().name("pty-close".into()).spawn(move || drop(master));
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

/// The child process, through our own duplicate of its handle.
///
/// Not portable-pty's `clone_killer()`: in 0.9.0 `WinChildKiller::kill` inverts the
/// `TerminateProcess` result (returns `Err` on success, `Ok` on failure).
struct Process(OwnedHandle);

impl Process {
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
/// - CPR `ESC[6n`: portable-pty creates every pseudoconsole with `PSEUDOCONSOLE_INHERIT_CURSOR`,
///   so the host asks where the cursor is, and the child cannot run until a report arrives. A new
///   session's cursor is at the origin: `ESC[1;1R`.
/// - DA1 `ESC[c`: OpenConsole (the bundled host) also asks for the terminal's device attributes
///   and waits for them (up to about a second) before it starts the child. The reply is the one
///   xterm.js gives, `ESC[?1;2c`, with no attribute 28: with 28, OpenConsole would use rectangular
///   area operations (DECCRA), which xterm.js lacks (microsoft/terminal `getset.cpp`).
///
/// The inbox conhost sends only the CPR; OpenConsole sends `ESC[1t ESC[6n ESC[c ESC[?1004h
/// ESC[?9001h`. (`ESC[1t`, de-iconify, asks nothing, and xterm.js ignores it.)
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
#[derive(Default)]
struct StartupRequests {
    /// A possible request at the end of the previous chunk, not yet forwarded.
    held: Vec<u8>,
    seen: usize,
    answered: [bool; STARTUP_REQUESTS.len()],
    done: bool,
}

impl StartupRequests {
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
                        replies.extend_from_slice(reply);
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

/// Starts `spec` in a new pseudoconsole. `on_output` runs on a reader thread for every chunk;
/// `on_exit` runs exactly once, only after the reader has drained all output.
pub fn spawn<O, E>(spec: &SpawnSpec, mut on_output: O, on_exit: E) -> Result<PtyHandles>
where
    O: FnMut(&[u8]) + Send + 'static,
    E: FnOnce(Option<u32>) + Send + 'static,
{
    // Before portable-pty's first use: it loads conpty.dll on the first pseudoconsole.
    crate::dll_search::load_conpty().context("restrict DLL search path")?;
    enable_ctrl_c_for_children();
    let pair = native_pty_system()
        .openpty(PtySize { rows: spec.rows, cols: spec.cols, pixel_width: 0, pixel_height: 0 })
        .context("openpty")?;
    let mut cmd = CommandBuilder::new(&spec.program);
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
    let mut reader = pair.master.try_clone_reader().context("pty reader")?;
    let writer = Arc::new(Mutex::new(pair.master.take_writer().context("pty writer")?));
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .with_context(|| format!("failed to start {}", spec.program.display()))?;
    drop(pair.slave);

    // The child is running. Until the waiter thread owns it, every failure must terminate it, or it
    // would run on with nobody waiting for it.
    let raw = child.as_raw_handle();
    // SAFETY: `child` owns this handle and is alive here; we only borrow it long enough to duplicate it.
    let duplicated = raw.map(|raw| unsafe { BorrowedHandle::borrow_raw(raw) }.try_clone_to_owned());
    let process = match duplicated {
        Some(Ok(handle)) => Arc::new(Process(handle)),
        failed => {
            match raw {
                // Not `child.kill()`: portable-pty's kill would itself duplicate the handle, unwrapping.
                Some(raw) => {
                    let _ = terminate_process(raw);
                }
                None => {
                    let _ = child.kill();
                }
            }
            return Err(match failed {
                Some(Err(e)) => anyhow::Error::from(e).context("duplicate process handle"),
                _ => anyhow!("child has no process handle"),
            });
        }
    };
    let master = Arc::new(Mutex::new(Some(pair.master)));

    let (drained_tx, drained_rx) = mpsc::channel::<()>();
    // Only for answering the startup requests; released as soon as those are settled.
    let mut answer = Some(Arc::clone(&writer));
    let reader_thread = std::thread::Builder::new().name("pty-reader".into()).spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        let mut startup = StartupRequests::default();
        let (mut filtered, mut replies) = (Vec::new(), Vec::new());
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                // Hot path once the startup requests are handled: the read buffer goes straight out.
                Ok(n) if startup.done => on_output(&buf[..n]),
                Ok(n) => {
                    filtered.clear();
                    replies.clear();
                    startup.filter(&buf[..n], &mut filtered, &mut replies);
                    if !replies.is_empty()
                        && let Some(answer) = &answer
                    {
                        let mut w = answer.lock().unwrap();
                        let _ = w.write_all(&replies).and_then(|()| w.flush());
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

    let master_for_waiter = Arc::clone(&master);
    let waiter_thread = std::thread::Builder::new().name("pty-waiter".into()).spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        // Closing the pseudoconsole makes ConPTY flush and the reader hit EOF. Taken out of the mutex
        // before the drop, and no other lock is held here: the close may wait on the reader.
        let closed = master_for_waiter.lock().unwrap().take();
        drop(closed);
        // Bounded so a misbehaving pipe can never swallow the exit event.
        let _ = drained_rx.recv_timeout(Duration::from_secs(3));
        on_exit(code);
    });
    if let Err(e) = waiter_thread {
        let _ = process.terminate();
        return Err(anyhow::Error::from(e).context("start pty waiter thread"));
    }

    Ok(PtyHandles { master, writer, process, kill_started: AtomicBool::new(false) })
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
        let mut f = StartupRequests::default();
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

    /// The reader holds a writer reference only to answer the startup cursor request; holding it
    /// until EOF would keep the input pipe open after every other handle is gone.
    #[test]
    fn reader_releases_the_writer_once_the_cursor_request_is_answered() {
        let spec = SpawnSpec {
            program: PathBuf::from("cmd.exe"),
            args: vec!["/k".into(), "echo kaava-%OS%-started".into()],
            cwd: std::env::temp_dir(),
            cols: 80,
            rows: 24,
            env: None,
        };
        let (tx, rx) = mpsc::channel();
        let h = spawn(&spec, move |b| drop(tx.send(b.to_vec())), |_| {}).expect("spawn");
        // The child runs only once the request is answered, so its output proves the answer was sent.
        let mut seen = Vec::new();
        while !String::from_utf8_lossy(&seen).contains("kaava-Windows_NT-started") {
            seen.extend(rx.recv_timeout(Duration::from_secs(30)).expect("no output from cmd.exe"));
        }
        let refs = Arc::strong_count(&h.writer);
        kill_all(&[&h]);
        assert_eq!(refs, 1, "the reader thread still holds the writer");
    }
}
