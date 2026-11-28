//! A test's own supervisor is never left running: a failed test once left one behind, which held
//! the exe open and broke the next build (link error 1104).
//!
//! [`StopOnDrop`] stops the supervisor of its state folder on every exit path, a panic too: through
//! `stop` first (bounded), then, if one is still running, by the pid it started ([`started`], or the
//! one the folder's endpoint file names), only once that process is shown to be this test's
//! `kaava-supervisor.exe` (its image path, and the start time recorded with its pid).
#![allow(dead_code)]

use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    time::{Duration, Instant},
};

use kaava_ipc::endpoint;

pub const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");
/// The longest `stop` may take here before it is given up on (and ended: it is this test's own).
const STOP_LIMIT: Duration = Duration::from_secs(30);

/// The supervisors started on each state folder: (folder, pid, start time).
static STARTED: Mutex<Vec<(PathBuf, u32, u64)>> = Mutex::new(Vec::new());

/// Records that this test started supervisor `pid` on `state` (its start time read now, so a pid
/// reused later is not taken for it). Call as soon as the pid is known.
pub fn started(state: &Path, pid: u32) {
    if let Some(at) = endpoint::process_started(pid) {
        STARTED.lock().unwrap_or_else(|e| e.into_inner()).push((state.to_path_buf(), pid, at));
    }
}

/// Stops `state`'s supervisor when dropped (see the module docs).
pub struct StopOnDrop(pub PathBuf);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        stop_and_kill(&self.0);
    }
}

/// `pid`, open (so its pid can't be reused while held), if it is still running and is the process
/// started at `at` from this test's supervisor exe.
fn ours(pid: u32, at: u64) -> Option<OwnedHandle> {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    // SAFETY: the handle is checked, then owned (closed on drop).
    let h = unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        OwnedHandle::from_raw_handle(h)
    };
    let same = |a: &Path, b: &Path| matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b);
    let image = image_of(&h)?;
    (!exited(&h, Duration::ZERO) && same(&image, Path::new(EXE)) && endpoint::process_started(pid) == Some(at)).then_some(h)
}

/// The image path of the process `h` holds.
fn image_of(h: &OwnedHandle) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
    let mut buf = vec![0u16; 32 * 1024];
    let mut n = buf.len() as u32;
    // SAFETY: an open handle and a correctly sized buffer.
    let ok = unsafe { QueryFullProcessImageNameW(h.as_raw_handle(), PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n) } != 0;
    ok.then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize])))
}

fn exited(h: &OwnedHandle, limit: Duration) -> bool {
    use windows_sys::Win32::{Foundation::WAIT_OBJECT_0, System::Threading::WaitForSingleObject};
    let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
    // SAFETY: an open handle.
    unsafe { WaitForSingleObject(h.as_raw_handle(), ms) == WAIT_OBJECT_0 }
}

/// Stops `state`'s supervisor: `stop`, then a kill of each process it started that still runs.
/// Never panics (it runs while a test unwinds).
pub fn stop_and_kill(state: &Path) {
    // The candidates, held open first: what this test started there, and what its file names.
    let mut pids: Vec<(u32, u64)> =
        STARTED.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|(s, ..)| s == state).map(|&(_, pid, at)| (pid, at)).collect();
    if let Some(ep) = endpoint::read(state) {
        pids.push((ep.pid, ep.started));
    }
    pids.sort_unstable();
    pids.dedup();
    let held: Vec<(u32, OwnedHandle)> = pids.into_iter().filter_map(|(pid, at)| ours(pid, at).map(|h| (pid, h))).collect();
    if let Ok(mut child) = Command::new(EXE)
        .arg("stop")
        .env("KAAVA_STATE_DIR", state)
        .env("KAAVA_TEST", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        let deadline = Instant::now() + STOP_LIMIT;
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    for (pid, h) in held {
        if !exited(&h, Duration::from_secs(2)) {
            kill(pid, &h);
        }
    }
}

/// Ends `pid` (held as `h`), and waits (bounded) for it to be gone.
fn kill(pid: u32, h: &OwnedHandle) {
    use windows_sys::Win32::System::Threading::TerminateProcess;
    eprintln!("guard: a supervisor (pid {pid}) outlived its test's stop: ending it");
    // SAFETY: an open handle with PROCESS_TERMINATE.
    unsafe { TerminateProcess(h.as_raw_handle(), 1) };
    exited(h, Duration::from_secs(10));
}

/// Whether `pid` (started at `at`) is a supervisor from this test's exe that still runs.
pub fn running(pid: u32, at: u64) -> bool {
    ours(pid, at).is_some()
}
