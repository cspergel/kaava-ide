use std::{
    fmt,
    io::{Read, Write},
    os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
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

pub struct PtyHandles {
    master: Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    process: ProcessKiller,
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
        let master = guard.as_ref().ok_or_else(|| anyhow!("session has exited"))?;
        master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
    }

    pub fn kill(&self) -> Result<()> {
        self.process.kill().context("failed to kill process")
    }
}

/// Terminates the child via our own duplicate of its process handle.
///
/// Not portable-pty's `clone_killer()`: in 0.9.0 `WinChildKiller::kill` inverts the
/// `TerminateProcess` result (returns `Err` on success, `Ok` on failure).
struct ProcessKiller(OwnedHandle);

impl ProcessKiller {
    fn kill(&self) -> std::io::Result<()> {
        use windows_sys::Win32::{
            Foundation::WAIT_OBJECT_0,
            System::Threading::{TerminateProcess, WaitForSingleObject},
        };
        let h = self.0.as_raw_handle();
        // SAFETY: `h` is a valid process handle owned by `self` for the duration of the calls.
        if unsafe { TerminateProcess(h, 1) } != 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        // Terminating a process that already exited fails with ACCESS_DENIED; that is success here.
        // SAFETY: as above; a zero timeout only polls.
        if unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0 { Ok(()) } else { Err(err) }
    }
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
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .with_context(|| format!("failed to start {}", spec.program.display()))?;
    drop(pair.slave);

    let raw = child.as_raw_handle().ok_or_else(|| anyhow!("child has no process handle"))?;
    // SAFETY: `child` owns this handle and is alive here; we only borrow it long enough to duplicate it.
    let process = ProcessKiller(unsafe { BorrowedHandle::borrow_raw(raw) }.try_clone_to_owned().context("duplicate process handle")?);
    let mut reader = pair.master.try_clone_reader().context("pty reader")?;
    let writer = Arc::new(Mutex::new(pair.master.take_writer().context("pty writer")?));
    let master = Arc::new(Mutex::new(Some(pair.master)));

    let (drained_tx, drained_rx) = mpsc::channel::<()>();
    let answer = Arc::clone(&writer);
    std::thread::Builder::new().name("pty-reader".into()).spawn(move || {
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
                    if startup.filter(&buf[..n], &mut filtered) {
                        let mut w = answer.lock().unwrap();
                        let _ = w.write_all(CURSOR_AT_ORIGIN).and_then(|()| w.flush());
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
    })?;

    let master_for_waiter = Arc::clone(&master);
    std::thread::Builder::new().name("pty-waiter".into()).spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        // Closing the pseudoconsole makes ConPTY flush and the reader hit EOF.
        let closed = master_for_waiter.lock().unwrap().take();
        drop(closed);
        // Bounded so a misbehaving pipe can never swallow the exit event.
        let _ = drained_rx.recv_timeout(Duration::from_secs(3));
        on_exit(code);
    })?;

    Ok(PtyHandles { master, writer, process })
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
}
