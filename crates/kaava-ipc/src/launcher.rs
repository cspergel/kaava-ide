use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use crate::endpoint::{self, Endpoint};

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win::spawn_detached;

/// How long `kaava-supervisor run` waits for the instance lock while another supervisor of the same
/// state directory holds it but is not serving: one starting up (well under a second) or shutting
/// down (up to ~9 s). After that it gives up and exits with an error.
pub const LOCK_WAIT: Duration = Duration::from_secs(20);

/// The `timeout` to give [`ensure_supervisor`]: [`LOCK_WAIT`] plus time to start, so that a launch
/// during a previous supervisor's shutdown is reported as the new supervisor's own success or
/// failure rather than as a launcher timeout.
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(LOCK_WAIT.as_secs() + 5);

/// The live supervisor of `state_dir`, starting `exe` detached if there is none, and waiting up to
/// `timeout` (normally [`DEFAULT_READY_TIMEOUT`]) for it to serve.
///
/// It never deletes the endpoint file, even a stale one: a file that does not read as live may be
/// one a concurrently started supervisor has just written, or a live one that failed to read once
/// (a sharing violation, say). The supervisor started here replaces a stale file itself, once it
/// holds the instance lock; one that loses the race to a concurrent launch exits, and the winner's
/// endpoint is returned once it has (so, barring a timeout, a supervisor started here outlives this
/// call only if it is the one serving).
pub fn ensure_supervisor(state_dir: &Path, exe: &Path, timeout: Duration) -> Result<Endpoint, String> {
    if let Some(ep) = endpoint::read_live(state_dir) {
        return Ok(ep);
    }
    fs::create_dir_all(state_dir).map_err(|e| format!("cannot create {}: {e}", state_dir.display()))?;
    let log_path = state_dir.join("supervisor.log");
    // Append, so the log of a supervisor that crashed survives the relaunch.
    let log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("cannot open {}: {e}", log_path.display()))?;
    let mut child = spawn_detached(exe, state_dir, log)
        .map_err(|e| format!("failed to start supervisor {}: {e}", exe.display()))?;

    let ours = child.pid();
    let deadline = Instant::now() + timeout;
    loop {
        let live = endpoint::read_live(state_dir);
        match (live, child.exit_code()) {
            (Some(ep), _) if ep.pid == ours => return Ok(ep),
            // Another supervisor serves (a concurrent launch's, or one whose file could not be read
            // a moment ago), and ours has exited, as it does once it sees that one live.
            (Some(ep), Some(_)) => return Ok(ep),
            (None, Some(code)) => {
                return Err(format!(
                    "supervisor exited with code {code} before it was ready; see {}",
                    log_path.display()
                ));
            }
            // Ours is still starting or waiting for the lock. Even if another one serves, wait
            // for ours to exit: left running, it would take over, unasked, once that one stops.
            (live, None) if Instant::now() >= deadline => {
                return live.ok_or_else(|| {
                    format!("supervisor did not become ready within {timeout:?}; see {}", log_path.display())
                });
            }
            (_, None) => thread::sleep(Duration::from_millis(100)),
        }
    }
}

#[cfg(not(windows))]
struct Process(std::process::Child);

#[cfg(not(windows))]
impl Process {
    /// `Some` once the child has exited (-1 if killed by a signal).
    fn exit_code(&mut self) -> Option<i32> {
        self.0.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1))
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }
}

#[cfg(not(windows))]
fn spawn_detached(exe: &Path, state_dir: &Path, log: fs::File) -> std::io::Result<Process> {
    use std::process::{Command, Stdio};
    Command::new(exe)
        .env("KAAVA_STATE_DIR", state_dir)
        .current_dir(state_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .spawn()
        .map(Process)
}
