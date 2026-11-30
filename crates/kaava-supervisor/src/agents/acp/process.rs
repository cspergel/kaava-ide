//! An ACP agent's process (AX6): three pipes (no ConPTY), `CREATE_NO_WINDOW`, the tab's
//! environment (the user's, with its launch profile applied), in a job object of its own that kills
//! the agent and everything it started when the session ends (or the supervisor goes away:
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`). Kaava starts nothing else for an agent: no file system and
//! no terminal are offered (AX3), so no command of the agent's ever runs as Kaava's.

use std::{
    path::PathBuf,
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio},
};

use crate::environment::EnvVars;

/// `CREATE_NO_WINDOW`: a console program that must never flash a window (as git.rs).
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What starts an agent: exactly its program and arguments (built by `launch.rs`), in its folder,
/// with its environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: EnvVars,
}

/// A started agent.
pub struct Started {
    pub child: Child,
    pub stdin: ChildStdin,
    pub stdout: ChildStdout,
    pub stderr: ChildStderr,
    pub job: Option<Job>,
}

/// Starts `spec`'s program (see the module docs).
pub fn start(spec: &Spec) -> std::io::Result<Started> {
    let mut c = Command::new(&spec.exe);
    c.args(&spec.args).current_dir(&spec.cwd).env_clear().envs(spec.env.iter().map(|(k, v)| (k, v))).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = CREATE_NO_WINDOW;
    let mut child = c.spawn()?;
    let job = Job::new().filter(|j| j.assign(&child));
    let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        return Err(std::io::Error::other("the agent's pipes were not made"));
    };
    Ok(Started { child, stdin, stdout, stderr, job })
}

/// A job object its processes die with (as Capture's, `mockups/capture.rs`).
pub struct Job(#[cfg(windows)] windows_sys::Win32::Foundation::HANDLE);

// SAFETY: a job handle is a kernel handle, usable from any thread.
#[cfg(windows)]
unsafe impl Send for Job {}
// SAFETY: as above; the calls made through it are thread-safe.
#[cfg(windows)]
unsafe impl Sync for Job {}

impl Job {
    #[cfg(windows)]
    fn new() -> Option<Job> {
        use windows_sys::Win32::System::JobObjects::{CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject};
        // SAFETY: an unnamed job with default security; its limit set from a zeroed struct.
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(h, JobObjectExtendedLimitInformation, (&raw const info).cast(), std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            Some(Job(h))
        }
    }

    #[cfg(not(windows))]
    fn new() -> Option<Job> {
        None
    }

    #[cfg(windows)]
    fn assign(&self, child: &Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: both handles are live (the child's is borrowed for the call).
        unsafe { windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(self.0, child.as_raw_handle()) != 0 }
    }

    #[cfg(not(windows))]
    fn assign(&self, _child: &Child) -> bool {
        false
    }

    /// Kills every process in it.
    pub fn kill(&self) {
        // SAFETY: a live job handle.
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0, 1)
        };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: closing our handle kills what is left in it (KILL_ON_JOB_CLOSE).
        #[cfg(windows)]
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0)
        };
    }
}
