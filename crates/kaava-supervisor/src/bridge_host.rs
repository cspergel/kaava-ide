//! Starting and stopping `kaava-bridge.exe` (docs/plans/2026-11-27-phone-companion.md, CP9 and
//! Task 5): the supervisor runs it only while the `phone` setting is `on`, and stops it when it
//! turns `off`. **Off is nothing:** no process, no task, no thread, no port (gate PH1).
//!
//! - **Its argv is fixed:** `--state <the supervisor's state folder>`, nothing else (the bridge
//!   reads the endpoint file there), with stdin a pipe the supervisor holds: the bridge exits when
//!   it closes, so it never outlives the supervisor. No window, never in the foreground.
//! - **Stopped** by closing that pipe, then killed by its handle if it hasn't gone within
//!   [`STOP_GRACE`].
//! - **A crash is restarted** at most [`MAX_RESTARTS`] times in [`RESTART_WINDOW`]; after that it
//!   stays stopped and [`BridgeHost::failed`] says so until Phone is turned on again.

use std::{
    collections::VecDeque,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::{sync::oneshot, time::Instant};

/// Restarts after a crash, at most, within [`RESTART_WINDOW`].
pub const MAX_RESTARTS: usize = 3;
pub const RESTART_WINDOW: Duration = Duration::from_secs(600);
/// How long a stopped bridge has to exit after its stdin closes.
pub const STOP_GRACE: Duration = Duration::from_secs(2);
/// `CREATE_NO_WINDOW`: a console program that must never flash a window (as git.rs).
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Where the bridge is and what it is given.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub exe: PathBuf,
    pub state_dir: PathBuf,
}

impl BridgeConfig {
    /// `kaava-bridge.exe` beside this supervisor's own executable.
    pub fn beside_me(state_dir: PathBuf) -> std::io::Result<Self> {
        Ok(Self { exe: std::env::current_exe()?.with_file_name("kaava-bridge.exe"), state_dir })
    }
}

#[derive(Default)]
struct Inner {
    /// Phone is on: a runner task exists, holding this to stop it.
    stop: Option<oneshot::Sender<()>>,
    /// The bridge running now.
    pid: Option<u32>,
    /// How many times it was started (tests).
    starts: u64,
    failed: Option<String>,
}

/// The bridge's host in the supervisor.
pub struct BridgeHost {
    config: Option<BridgeConfig>,
    inner: Arc<Mutex<Inner>>,
}

impl BridgeHost {
    /// `None`: no bridge can be started (an in-process test server that doesn't ask for one).
    pub fn new(config: Option<BridgeConfig>) -> Self {
        Self { config, inner: Arc::default() }
    }

    /// Phone on or off. On starts the bridge (on the current tokio runtime) unless it runs; off
    /// stops it. Turning it on again clears an earlier failure.
    pub fn set_on(&self, on: bool) {
        let mut inner = self.inner.lock().unwrap();
        if !on {
            if let Some(stop) = inner.stop.take() {
                let _ = stop.send(());
            }
            return;
        }
        if inner.stop.is_some() {
            return;
        }
        let Some(config) = self.config.clone() else { return };
        inner.failed = None;
        let (tx, rx) = oneshot::channel();
        inner.stop = Some(tx);
        tokio::spawn(run(config, Arc::clone(&self.inner), rx));
    }

    /// The bridge's process id while it runs.
    pub fn pid(&self) -> Option<u32> {
        self.inner.lock().unwrap().pid
    }

    /// Phone is on (the bridge runs, or is being restarted).
    pub fn is_on(&self) -> bool {
        self.inner.lock().unwrap().stop.is_some()
    }

    /// How many times the bridge was started since this host was made.
    pub fn starts(&self) -> u64 {
        self.inner.lock().unwrap().starts
    }

    /// Why the bridge stopped for good, if it did.
    pub fn failed(&self) -> Option<String> {
        self.inner.lock().unwrap().failed.clone()
    }
}

impl Drop for BridgeHost {
    fn drop(&mut self) {
        self.set_on(false);
    }
}

fn spawn(config: &BridgeConfig) -> std::io::Result<tokio::process::Child> {
    let mut c = tokio::process::Command::new(&config.exe);
    c.arg("--state").arg(&config.state_dir).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c.spawn()
}

/// Runs the bridge until `stop`, restarting a crash within the cap.
async fn run(config: BridgeConfig, inner: Arc<Mutex<Inner>>, mut stop: oneshot::Receiver<()>) {
    let mut crashes: VecDeque<Instant> = VecDeque::new();
    loop {
        let mut child = match spawn(&config) {
            Ok(c) => c,
            Err(e) => {
                let mut i = inner.lock().unwrap();
                (i.failed, i.stop, i.pid) = (Some(format!("kaava-bridge could not start: {e}")), None, None);
                return;
            }
        };
        {
            let mut i = inner.lock().unwrap();
            i.pid = child.id();
            i.starts += 1;
        }
        let stdin = child.stdin.take();
        tokio::select! {
            status = child.wait() => {
                inner.lock().unwrap().pid = None;
                drop(stdin);
                let now = Instant::now();
                while crashes.front().is_some_and(|t| now.duration_since(*t) > RESTART_WINDOW) {
                    crashes.pop_front();
                }
                if crashes.len() >= MAX_RESTARTS {
                    let code = status.ok().and_then(|s| s.code());
                    let mut i = inner.lock().unwrap();
                    i.failed = Some(format!("kaava-bridge stopped {} times in 10 minutes (last exit code {code:?}): Phone is paused", MAX_RESTARTS + 1));
                    i.stop = None;
                    return;
                }
                crashes.push_back(now);
            }
            _ = &mut stop => {
                drop(stdin);
                if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_err() {
                    let _ = child.kill().await;
                }
                inner.lock().unwrap().pid = None;
                return;
            }
        }
    }
}
