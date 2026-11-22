use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::endpoint::{self, Endpoint};

pub fn ensure_supervisor(state_dir: &Path, exe: &Path, timeout: Duration) -> Result<Endpoint, String> {
    if let Some(ep) = endpoint::read_live(state_dir) {
        return Ok(ep);
    }
    let _ = fs::remove_file(endpoint::endpoint_path(state_dir));
    fs::create_dir_all(state_dir).map_err(|e| format!("cannot create {}: {e}", state_dir.display()))?;
    spawn_detached(exe, state_dir)
        .map_err(|e| format!("failed to start supervisor {}: {e}", exe.display()))?;

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(ep) = endpoint::read_live(state_dir) {
            return Ok(ep);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "supervisor did not become ready within {timeout:?}; see {}",
        state_dir.join("supervisor.log").display()
    ))
}

fn spawn_detached(exe: &Path, state_dir: &Path) -> std::io::Result<()> {
    let log = fs::File::create(state_dir.join("supervisor.log"))?;
    let mut cmd = Command::new(exe);
    cmd.env("KAAVA_STATE_DIR", state_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log));

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Breakaway lets the supervisor outlive a parent job (e.g. a terminal that kills its job on close).
        // It fails with ACCESS_DENIED when the job forbids breakaway; retry without it.
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        if cmd.spawn().is_ok() {
            return Ok(());
        }
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn().map(|_| ())
}
