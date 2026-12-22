//! Starting and stopping `kaava-bridge.exe` (docs/plans/2026-11-27-phone-companion.md, CP9 and
//! Task 5): the supervisor runs it only while the `phone` setting is `on`, and stops it when it
//! turns `off`. **Off is nothing:** no process, no task, no thread, no port (gate PH1).
//!
//! - **Its argv is fixed:** `--state <the supervisor's state folder>`, nothing else (the bridge
//!   reads the endpoint file there), with stdin a pipe the supervisor holds: the bridge exits when
//!   it closes, so it never outlives the supervisor. No window, never in the foreground.
//! - **Its stdin and stdout are the control link** (Task 6): one JSON line each way,
//!   [`kaava_ipc::ToBridge`] in ([`BridgeHost::send`]) and [`kaava_ipc::FromBridge`] out, handed
//!   to the [`BridgeEvent`] receiver given at [`BridgeHost::with_events`] (pairing, in
//!   `phone_pair.rs`). Only the supervisor holds these pipes: no phone can reach them.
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

use kaava_ipc::{FromBridge, ToBridge};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
    time::Instant,
};

/// Restarts after a crash, at most, within [`RESTART_WINDOW`].
pub const MAX_RESTARTS: usize = 3;
pub const RESTART_WINDOW: Duration = Duration::from_secs(600);
/// How long a stopped bridge has to exit after its stdin closes.
pub const STOP_GRACE: Duration = Duration::from_secs(2);
/// What was just sent to the phones reaches them in this time, before a bridge turned off is stopped.
const LAST_WORDS: Duration = Duration::from_millis(250);
/// `CREATE_NO_WINDOW`: a console program that must never flash a window (as git.rs).
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The longest line the bridge may say (a device list is far shorter).
const MAX_LINE: usize = 64 * 1024;

/// Where the bridge is and what it is given.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub exe: PathBuf,
    pub state_dir: PathBuf,
    /// Variables added to its environment: none in the app. A test names its Tailscale stand-in
    /// here (`KAAVA_TEST=1` and `KAAVA_TAILSCALE`; `kaava-bridge/src/tailscale.rs`), so no test
    /// ever runs the real `tailscale`.
    pub env: Vec<(String, String)>,
}

impl BridgeConfig {
    /// `kaava-bridge.exe` beside this supervisor's own executable.
    pub fn beside_me(state_dir: PathBuf) -> std::io::Result<Self> {
        Ok(Self { exe: std::env::current_exe()?.with_file_name("kaava-bridge.exe"), state_dir, env: Vec::new() })
    }
}

/// What the running bridge did, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeEvent {
    /// A bridge started: send it its keys and devices now.
    Started,
    /// A line it said.
    Said(FromBridge),
    /// It stopped (turned off, crashed, or could not start).
    Stopped,
}

#[derive(Default)]
struct Inner {
    /// Phone is on: a runner task exists, holding this to stop it.
    stop: Option<oneshot::Sender<()>>,
    /// The bridge running now.
    pid: Option<u32>,
    /// Lines for the running bridge's stdin.
    lines: Option<mpsc::UnboundedSender<String>>,
    /// How many times it was started (tests).
    starts: u64,
    failed: Option<String>,
}

/// The bridge's host in the supervisor.
pub struct BridgeHost {
    config: Option<BridgeConfig>,
    inner: Arc<Mutex<Inner>>,
    /// Held while a bridge runs: one at a time.
    one: Arc<tokio::sync::Mutex<()>>,
    events: Option<mpsc::UnboundedSender<BridgeEvent>>,
}

impl BridgeHost {
    /// `None`: no bridge can be started (an in-process test server that doesn't ask for one).
    pub fn new(config: Option<BridgeConfig>) -> Self {
        Self { config, inner: Arc::default(), one: Arc::default(), events: None }
    }

    /// As [`Self::new`], with what the bridge says sent to `events`.
    pub fn with_events(config: Option<BridgeConfig>, events: mpsc::UnboundedSender<BridgeEvent>) -> Self {
        Self { config, inner: Arc::default(), one: Arc::default(), events: Some(events) }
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
        tokio::spawn(run(config, Arc::clone(&self.inner), Arc::clone(&self.one), rx, self.events.clone()));
    }

    /// One line to the running bridge; `false` if none runs.
    pub fn send(&self, m: &ToBridge) -> bool {
        let inner = self.inner.lock().unwrap();
        let Some(tx) = &inner.lines else { return false };
        let mut line = serde_json::to_string(m).expect("serializable");
        line.push('\n');
        tx.send(line).is_ok()
    }

    /// Whether a bridge runs now (its pipes are open).
    pub fn running(&self) -> bool {
        self.inner.lock().unwrap().lines.is_some()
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
    c.arg("--state").arg(&config.state_dir).envs(config.env.iter().map(|(k, v)| (k, v))).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c.spawn()
}

/// Writes `lines` to the bridge's stdin until either ends.
async fn write_lines(mut stdin: tokio::process::ChildStdin, mut lines: mpsc::UnboundedReceiver<String>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            break;
        }
    }
}

/// Reads the bridge's lines until its stdout closes. A line that isn't a message is skipped.
async fn read_lines(stdout: tokio::process::ChildStdout, events: Option<mpsc::UnboundedSender<BridgeEvent>>) {
    let mut lines = BufReader::new(stdout).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.len() > MAX_LINE {
            continue;
        }
        if let (Some(ev), Ok(m)) = (&events, serde_json::from_str::<FromBridge>(&line)) {
            let _ = ev.send(BridgeEvent::Said(m));
        }
    }
}

/// Runs the bridge until `stop`, restarting a crash within the cap.
async fn run(config: BridgeConfig, inner: Arc<Mutex<Inner>>, one: Arc<tokio::sync::Mutex<()>>, mut stop: oneshot::Receiver<()>, events: Option<mpsc::UnboundedSender<BridgeEvent>>) {
    // Off, then on again at once: the old bridge has gone (and let go of its port) before the new one.
    let _one = tokio::select! {
        one = one.lock() => one,
        _ = &mut stop => return,
    };
    let tell = |e: BridgeEvent| {
        if let Some(ev) = &events {
            let _ = ev.send(e);
        }
    };
    let mut crashes: VecDeque<Instant> = VecDeque::new();
    loop {
        let mut child = match spawn(&config) {
            Ok(c) => c,
            Err(e) => {
                let mut i = inner.lock().unwrap();
                (i.failed, i.stop, i.pid) = (Some(format!("kaava-bridge could not start: {e}")), None, None);
                drop(i);
                tell(BridgeEvent::Stopped);
                return;
            }
        };
        let (tx, rx) = mpsc::unbounded_channel();
        let writer = child.stdin.take().map(|stdin| tokio::spawn(write_lines(stdin, rx)));
        let reader = child.stdout.take().map(|stdout| tokio::spawn(read_lines(stdout, events.clone())));
        {
            let mut i = inner.lock().unwrap();
            i.pid = child.id();
            i.starts += 1;
            i.lines = Some(tx);
        }
        tell(BridgeEvent::Started);
        // Closing the pipe (its sender, then the writer and its stdin) is the bridge's stop.
        let close = |inner: &Mutex<Inner>| {
            inner.lock().unwrap().lines = None;
            if let Some(w) = &writer {
                w.abort();
            }
        };
        tokio::select! {
            status = child.wait() => {
                inner.lock().unwrap().pid = None;
                close(&inner);
                if let Some(r) = reader {
                    let _ = tokio::time::timeout(STOP_GRACE, r).await;
                }
                tell(BridgeEvent::Stopped);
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
                // What the phones were just told (`remote_off`) reaches them first.
                tokio::time::sleep(LAST_WORDS).await;
                close(&inner);
                if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_err() {
                    let _ = child.kill().await;
                }
                inner.lock().unwrap().pid = None;
                if let Some(r) = reader {
                    r.abort();
                }
                tell(BridgeEvent::Stopped);
                return;
            }
        }
    }
}
