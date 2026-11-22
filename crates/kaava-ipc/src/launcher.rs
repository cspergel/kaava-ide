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

pub fn ensure_supervisor(state_dir: &Path, exe: &Path, timeout: Duration) -> Result<Endpoint, String> {
    if let Some(ep) = endpoint::read_live(state_dir) {
        return Ok(ep);
    }
    let _ = fs::remove_file(endpoint::endpoint_path(state_dir));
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

    let deadline = Instant::now() + timeout;
    loop {
        if let Some(ep) = endpoint::read_live(state_dir) {
            return Ok(ep);
        }
        if let Some(code) = child.exit_code() {
            // It may have exited because a concurrent launch won the race; that one counts.
            if let Some(ep) = endpoint::read_live(state_dir) {
                return Ok(ep);
            }
            return Err(format!(
                "supervisor exited with code {code} before it was ready; see {}",
                log_path.display()
            ));
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "supervisor did not become ready within {timeout:?}; see {}",
                log_path.display()
            ));
        }
        thread::sleep(Duration::from_millis(100));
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
