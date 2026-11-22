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

const CURSOR_REQUEST: &[u8] = b"\x1b[6n";
const CURSOR_AT_ORIGIN: &[u8] = b"\x1b[1;1R";
/// The request is ConPTY's very first output; stop looking (and holding bytes back) after this.
const CURSOR_REQUEST_WINDOW: usize = 4096;

/// Answers ConPTY's startup cursor-position request on the terminal's behalf.
///
/// portable-pty creates every pseudoconsole with `PSEUDOCONSOLE_INHERIT_CURSOR`, so ConPTY opens
/// each session with `ESC[6n` and the child cannot run until a cursor report arrives. Sessions
/// must run with no client attached, and a new session's cursor is at the origin, so the supervisor
/// answers `ESC[1;1R` itself and removes the request from the stream: if a client answered it too,
/// ConPTY would read the extra report as an F3 keypress — and replaying scrollback on every
/// reattach would send another one.
#[derive(Default)]
struct CursorRequest {
    /// Bytes of a possible request at the end of the previous chunk, not yet forwarded.
    held: usize,
    seen: usize,
    done: bool,
}

impl CursorRequest {
    /// Appends the bytes of `chunk` to forward to `out`; true when this chunk completed the request.
    fn filter(&mut self, chunk: &[u8], out: &mut Vec<u8>) -> bool {
        if self.done {
            out.extend_from_slice(chunk);
            return false;
        }
        for (i, &b) in chunk.iter().enumerate() {
            if b == CURSOR_REQUEST[self.held] {
                self.held += 1;
                if self.held == CURSOR_REQUEST.len() {
                    self.held = 0;
                    self.done = true;
                    out.extend_from_slice(&chunk[i + 1..]);
                    return true;
                }
            } else {
                out.extend_from_slice(&CURSOR_REQUEST[..self.held]);
                self.held = usize::from(b == CURSOR_REQUEST[0]);
                if self.held == 0 {
                    out.push(b);
                }
            }
        }
        self.seen += chunk.len();
        if self.seen >= CURSOR_REQUEST_WINDOW {
            self.finish(out);
        }
        false
    }

    /// Stops looking and releases any held-back bytes.
    fn finish(&mut self, out: &mut Vec<u8>) {
        out.extend_from_slice(&CURSOR_REQUEST[..self.held]);
        self.held = 0;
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
    crate::dll_search::harden_dll_search().context("restrict DLL search path")?;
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
    // Only for answering the startup cursor request; released as soon as that is settled.
    let mut answer = Some(Arc::clone(&writer));
    let reader_thread = std::thread::Builder::new().name("pty-reader".into()).spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        let mut startup = CursorRequest::default();
        let mut filtered = Vec::new();
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                // Hot path once the startup request is handled: the read buffer goes straight out.
                Ok(n) if startup.done => on_output(&buf[..n]),
                Ok(n) => {
                    filtered.clear();
                    if startup.filter(&buf[..n], &mut filtered)
                        && let Some(answer) = &answer
                    {
                        let mut w = answer.lock().unwrap();
                        let _ = w.write_all(CURSOR_AT_ORIGIN).and_then(|()| w.flush());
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

    /// Feeds `chunks` through one filter; returns (forwarded bytes per chunk, index of the chunk
    /// that completed the request).
    fn run(chunks: &[&[u8]]) -> (Vec<Vec<u8>>, Option<usize>) {
        let mut f = CursorRequest::default();
        let mut answered_at = None;
        let out = chunks
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut out = Vec::new();
                if f.filter(c, &mut out) {
                    assert!(answered_at.is_none(), "answered twice");
                    answered_at = Some(i);
                }
                out
            })
            .collect();
        (out, answered_at)
    }

    #[test]
    fn strips_the_startup_cursor_request_and_reports_it_once() {
        let (out, at) = run(&[b"\x1b[?9001h\x1b[?1004h\x1b[6n", b"PS C:\\> "]);
        assert_eq!(out, vec![b"\x1b[?9001h\x1b[?1004h".to_vec(), b"PS C:\\> ".to_vec()]);
        assert_eq!(at, Some(0));
    }

    #[test]
    fn finds_a_request_split_across_chunks_without_losing_bytes() {
        let (out, at) = run(&[b"ab\x1b", b"[6", b"nxy"]);
        assert_eq!(out.concat(), b"abxy");
        assert_eq!(at, Some(2));
    }

    #[test]
    fn a_partial_match_that_fails_is_forwarded_unchanged() {
        // ESC [ 6 followed by something other than `n`, then a real request after a repeated ESC.
        let (out, at) = run(&[b"\x1b[6", b"x\x1b\x1b[6n!"]);
        assert_eq!(out.concat(), b"\x1b[6x\x1b!");
        assert_eq!(at, Some(1));
    }

    #[test]
    fn only_the_first_request_is_answered_and_later_ones_pass_through() {
        let (out, at) = run(&[b"\x1b[6n", b"\x1b[6n"]);
        assert_eq!(out, vec![b"".to_vec(), b"\x1b[6n".to_vec()]);
        assert_eq!(at, Some(0));
    }

    #[test]
    fn gives_up_after_the_startup_window_and_releases_held_bytes() {
        let mut first = vec![b'.'; CURSOR_REQUEST_WINDOW - 1];
        first.push(0x1b); // a held-back ESC right at the window edge
        let (out, at) = run(&[&first, b"[6n"]);
        assert_eq!(out.concat(), [first.as_slice(), b"[6n"].concat());
        assert_eq!(at, None);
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
