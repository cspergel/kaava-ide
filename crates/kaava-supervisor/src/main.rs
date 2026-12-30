//! `kaava-supervisor [run]` serves sessions until stopped; `kaava-supervisor stop` stops the one
//! running for this state directory (`KAAVA_STATE_DIR`, else `%LOCALAPPDATA%\Kaava`).
//!
//! The desktop app starts `run` through `kaava_ipc::launcher::ensure_supervisor`, which detaches
//! it and sends its stderr to `supervisor.log` in the state directory. Nothing here logs the token
//! or any session's environment.
use std::{
    convert::Infallible,
    path::Path,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, Endpoint, ServerMsg, endpoint, launcher::LOCK_WAIT, paths};
use kaava_supervisor::{dir_watch::DirWatch, dll_search::ConsoleHost, instance::InstanceLock, server, session::SessionManager, state};
use tokio::{net::TcpListener, sync::Notify};
use tokio_tungstenite::{connect_async, tungstenite::Message};

/// Each session's raw output ring: catch-ups of a tab held hidden (up to `session::CATCH_UP_MAX`),
/// and full replays only after its engine failed; every other replay is a snapshot of the engine.
const RAW_RING: usize = 512 * 1024;
/// How long `stop` waits for the supervisor to exit. Stopping can take ~9 s: in-flight spawns
/// (≤ 3 s), a session still starting (≤ 2 s), the close grace (3 s), terminating stragglers (1 s).
const STOP_WAIT: Duration = Duration::from_secs(15);
/// At a stop, how long the state database waits for the sessions' exits to be recorded.
const EXITS_WAIT: Duration = Duration::from_secs(3);
/// How long `stop` waits for the supervisor to accept its token.
const HELLO_WAIT: Duration = Duration::from_secs(10);
/// How often `run` checks that the endpoint file is still its own (see [`keep_endpoint`]) when it
/// cannot be told of changes, or while rewriting the file fails.
const ENDPOINT_CHECK: Duration = Duration::from_secs(2);
/// How often it checks with nothing changing in the state directory: for a change notification
/// that never comes (a network or redirected path).
const ENDPOINT_FALLBACK: Duration = Duration::from_secs(60);

enum Cmd {
    Run,
    Stop,
}

fn main() -> Result<()> {
    // First, before anything can load a DLL by bare name (the async runtime included).
    kaava_supervisor::dll_search::harden_dll_search().context("restrict DLL search path")?;
    // A panic's message may hold a session's text (a screen, a title, a command line): the log
    // (`supervisor.log`) gets where it happened, never what it said.
    state::quiet_panics();
    let cmd = match std::env::args().nth(1).as_deref() {
        None | Some("run") => Cmd::Run,
        Some("stop") => Cmd::Stop,
        Some(other) => bail!("unknown command {other:?} (expected `run` or `stop`)"),
    };
    // An option not understood is no word to go on with: `--state-dir x` ignored would open the real folder.
    if let Some(more) = std::env::args().nth(2) {
        bail!("unexpected {more:?} after the command (the state folder is set with KAAVA_STATE_DIR)");
    }
    let state_dir = paths::state_dir()?;
    // Before anything is created there: a test never runs (or stops) the user's own supervisor,
    // and the state database needs a local disk (see `state::guard`).
    state::guard::check_not_real_state(&state_dir)?;
    if matches!(cmd, Cmd::Run) {
        state::guard::check_local(&state_dir)?;
    }
    std::fs::create_dir_all(&state_dir).with_context(|| format!("create {}", state_dir.display()))?;
    // The log (`supervisor.log`, this process's stderr) through the redactor: a live tab's key is
    // masked in any line before it is written (the adapters plan, AP11). Dropped last, after the
    // runtime, so the last lines are written.
    let _log = if matches!(cmd, Cmd::Run) { state::redact::LogFilter::install() } else { None };
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let result = match cmd {
        Cmd::Run => runtime.block_on(run(&state_dir)),
        Cmd::Stop => runtime.block_on(stop(&state_dir)),
    };
    // Don't wait on a blocking task that is still stuck (a spawn that outlived the drain, say).
    runtime.shutdown_timeout(Duration::from_secs(1));
    result
}

async fn run(state_dir: &Path) -> Result<()> {
    let shutdown = Arc::new(Notify::new());
    console::install_handler(Arc::clone(&shutdown))?;

    // One supervisor per state directory (see `instance`).
    let deadline = Instant::now() + LOCK_WAIT;
    let _lock = loop {
        if let Some(lock) = InstanceLock::try_acquire(state_dir)? {
            break lock;
        }
        if let Some(ep) = endpoint::read_live(state_dir) {
            eprintln!("kaava-supervisor already running (pid {}, port {})", ep.pid, ep.port);
            return Ok(());
        }
        if Instant::now() >= deadline {
            bail!("another kaava-supervisor holds the lock for {} but is not serving", state_dir.display());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    // We are the only supervisor for this directory, so any endpoint file here is stale: replace it.

    // The state database, opened by this supervisor alone (it holds the lock). If it cannot be
    // opened, sessions still run, with nothing saved.
    let opening = Instant::now();
    let store = match state::Store::open(state_dir) {
        Ok(store) => {
            eprintln!("{}", open_line(store.opened(), opening.elapsed()));
            Some(Arc::new(store))
        }
        Err(e) => {
            eprintln!("state.db could not be opened ({e:#}); running with nothing saved");
            None
        }
    };

    // Exactly 127.0.0.1:0: `serve` refuses any non-loopback address.
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let token = server::new_token();
    let pid = std::process::id();
    let started = endpoint::process_started(pid).context("read own process creation time")?;
    let ep = Endpoint { port, token: token.clone(), pid, started };
    endpoint::write(state_dir, &ep).context("write endpoint file")?;
    eprintln!("kaava-supervisor {} listening on 127.0.0.1:{port} (pid {pid})", env!("CARGO_PKG_VERSION"));
    // Loaded up front, so the log says which console host the sessions get (see `dll_search`).
    match kaava_supervisor::dll_search::load_conpty().context("load ConPTY")? {
        ConsoleHost::Bundled(dir) => eprintln!("sessions run under the bundled OpenConsole in {}", dir.display()),
        ConsoleHost::Inbox(why) => eprintln!("sessions run under the inbox conhost: {why}"),
    }

    // Sessions are kept in the state database, and those it kept for their tabs come back.
    let manager = match &store {
        Some(store) => SessionManager::new(RAW_RING).with_store(Arc::clone(store)).unwrap_or_else(|e| {
            eprintln!("state.db: sessions could not be restored ({e:#}); running with nothing saved");
            SessionManager::new(RAW_RING)
        }),
        None => SessionManager::new(RAW_RING),
    };
    let manager = Arc::new(manager);
    // The quota forecaster's usage service (its plan, Task 5): this PC's transcripts, read-only,
    // and the opt-in status line's samples in Kaava's own folder.
    manager.start_usage(kaava_supervisor::usage::service::Config::system(
        kaava_supervisor::agents::claude::claude_dir(None),
        Some(kaava_supervisor::usage::statusline::dir(state_dir)),
        store.clone(),
    ));
    // The phone companion's bridge, beside this executable: started only while Phone is on.
    let config = server::ServerConfig { bridge: kaava_supervisor::bridge_host::BridgeConfig::beside_me(state_dir.to_path_buf()).ok(), ..server::ServerConfig::default() };
    // The endpoint keeper runs alongside `serve` in this task and is dropped when `serve` returns
    // (never mid-write: its writes do not await), so it cannot bring the file back after removal.
    let result = tokio::select! {
        result = server::serve_with(listener, token.into(), Arc::clone(&manager), shutdown, config) => result,
        never = keep_endpoint(state_dir, &ep) => match never {},
    };
    endpoint::remove_if_owned(state_dir, pid);
    // Last, once every session's exit is recorded: marks the file cleanly closed.
    if let Some(store) = store {
        if !manager.wait_released(EXITS_WAIT) {
            eprintln!("state.db: some sessions had not exited after {EXITS_WAIT:?}; they will read as lost");
        }
        // The usage service's last flush before the close (E2E run 4).
        if let Err(e) = kaava_supervisor::usage::service::stop_then_close(manager.usage().map(|u| &**u), &store) {
            eprintln!("state.db did not close cleanly: {e:#}");
        }
    }
    match &result {
        Ok(()) => eprintln!("kaava-supervisor stopped"),
        Err(e) => eprintln!("kaava-supervisor stopped: {e:#}"),
    }
    result
}

/// Puts the endpoint file back whenever it is missing or not this supervisor's (deleted by hand or
/// by a cleanup tool, or overwritten). While this process holds the instance lock no other
/// supervisor can serve this state directory, so without its file it would run on unreachable:
/// `stop` would call it not running, and every new `run` would wait out [`LOCK_WAIT`] and fail.
///
/// It checks on every change to the state directory's files ([`DirWatch`]: at once, and with no
/// timer while nothing changes, so an idle supervisor is not woken), every [`ENDPOINT_FALLBACK`]
/// besides, and every [`ENDPOINT_CHECK`] while a rewrite keeps failing or if the directory cannot
/// be watched. The check and the rewrite run here, not on the watch's thread, so that dropping
/// this future (when `serve` returns) stops them: nothing can bring the file back after removal.
async fn keep_endpoint(state_dir: &Path, ep: &Endpoint) -> Infallible {
    let changed = Arc::new(Notify::new());
    let wake = Arc::clone(&changed);
    // `notify_one` stores a permit: a change that comes before the wait below is not missed.
    let watch = match DirWatch::start_named("dir-watch-endpoint", state_dir, ENDPOINT_FALLBACK, ENDPOINT_CHECK, move || wake.notify_one()) {
        Ok(watch) => Some(watch),
        Err(e) => {
            eprintln!("cannot watch {} for changes ({e}); checking the endpoint file every {ENDPOINT_CHECK:?}", state_dir.display());
            None
        }
    };
    // And once now: the file was written well before the watch, so a deletion in between told nobody.
    changed.notify_one();
    let polling = watch.is_none();
    let mut failing = false;
    loop {
        tokio::select! {
            () = changed.notified(), if !polling => {}
            () = tokio::time::sleep(ENDPOINT_CHECK), if polling || failing => {}
        }
        if endpoint::read(state_dir).as_ref() == Some(ep) {
            failing = false;
            continue;
        }
        // Same token, port and pid; written atomically and private, like the first time.
        match endpoint::write(state_dir, ep) {
            Ok(()) => {
                eprintln!("endpoint file was missing or not this supervisor's; rewrote it");
                failing = false;
            }
            Err(e) if !failing => {
                eprintln!("endpoint file is missing or not this supervisor's, and rewriting it failed: {e}");
                failing = true;
            }
            Err(_) => {} // already reported; keep trying quietly
        }
    }
}

async fn stop(state_dir: &Path) -> Result<()> {
    let Some(ep) = endpoint::read(state_dir) else {
        eprintln!("kaava-supervisor is not running");
        return Ok(());
    };
    // Opened before asking it to stop, so its pid cannot be reused before we see it exit. `None`
    // unless the endpoint's process (pid and creation time) is still running.
    let Some(process) = process::Process::open(ep.pid, ep.started) else {
        eprintln!("kaava-supervisor is not running");
        return Ok(());
    };
    if !endpoint::port_accepts(ep.port) {
        // Its process runs but its port is closed: it is already shutting down (it closes its
        // listener first and removes its endpoint file last), and its exe stays locked until it exits.
        eprintln!("kaava-supervisor (pid {}) is already shutting down; waiting for it to exit", ep.pid);
        return wait_for_exit(process, ep.pid).await;
    }
    // The handshake is bounded too: a listener that never answers must not hang `stop`.
    let hello = tokio::time::timeout(HELLO_WAIT, async {
        let (mut ws, _) = connect_async(format!("ws://127.0.0.1:{}", ep.port)).await.context("connect to the supervisor")?;
        ws.send(Message::Text(serde_json::to_string(&ClientMsg::Hello { token: ep.token.clone(), role: None })?.into())).await?;
        while let Some(frame) = ws.next().await {
            if let Message::Text(t) = frame? {
                let welcomed = matches!(serde_json::from_str(t.as_str()), Ok(ServerMsg::Welcome { .. }));
                return anyhow::Ok(welcomed.then_some(ws));
            }
        }
        Ok(None)
    })
    .await;
    let Ok(Ok(Some(mut ws))) = hello else {
        bail!("the process on port {} (pid {}) did not accept the endpoint file's token", ep.port, ep.pid);
    };
    ws.send(Message::Text(serde_json::to_string(&ClientMsg::Shutdown)?.into())).await?;
    // It closes its sessions, removes its endpoint file, then exits.
    wait_for_exit(process, ep.pid).await
}

/// Waits up to [`STOP_WAIT`] for the supervisor's process to exit.
async fn wait_for_exit(process: process::Process, pid: u32) -> Result<()> {
    let exited = tokio::task::spawn_blocking(move || process.wait(STOP_WAIT)).await?;
    if !exited {
        bail!("kaava-supervisor (pid {pid}) did not stop within {STOP_WAIT:?}");
    }
    eprintln!("kaava-supervisor (pid {pid}) stopped");
    Ok(())
}

mod process {
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        time::Duration,
    };

    use windows_sys::Win32::{
        Foundation::{FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };

    pub struct Process(OwnedHandle);

    impl Process {
        /// `None` unless `pid` is running (and ours to wait on) and was created at `started`
        /// (FILETIME ticks, as in the endpoint file): a pid alone may have been reused.
        pub fn open(pid: u32, started: u64) -> Option<Self> {
            // SAFETY: the handle is checked, then owned by OwnedHandle; out-pointers are locals.
            unsafe {
                let h = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if h.is_null() {
                    return None;
                }
                let handle = OwnedHandle::from_raw_handle(h);
                let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
                if GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user) == 0 {
                    return None;
                }
                let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
                (created == started && WaitForSingleObject(h, 0) == WAIT_TIMEOUT).then_some(Self(handle))
            }
        }

        /// Whether it exited within `limit`.
        pub fn wait(&self, limit: Duration) -> bool {
            let ms = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX);
            // SAFETY: the handle is open for as long as self lives.
            unsafe { WaitForSingleObject(self.0.as_raw_handle(), ms) == WAIT_OBJECT_0 }
        }
    }
}

/// The supervisor's console control handler.
///
/// The launcher starts the supervisor detached (`CREATE_NO_WINDOW`: a hidden console of its own)
/// in a new process group, which makes it ignore Ctrl+C — but `pty::spawn` clears that flag so
/// that sessions, which inherit it, handle ^C normally. Without a handler, a CTRL_C_EVENT or
/// CTRL_BREAK_EVENT on the supervisor's console would then end the supervisor and every session.
/// Handlers are not inherited, so sessions keep the default ^C behavior.
///
/// - CTRL_C / CTRL_BREAK: ignored. The supervisor has no interactive user to interrupt it; `stop`
///   is how it is ended.
/// - CTRL_CLOSE (its console is closed), CTRL_LOGOFF, CTRL_SHUTDOWN: a graceful shutdown, exactly
///   as for `stop`: sessions get their close event and grace period, and the endpoint file is
///   removed. Returning from the handler would let Windows end the process at once, so it blocks;
///   the process exits when `run` finishes, or when Windows' own deadline for the event passes
///   (about 5 s for a close), whichever comes first. (Windows does not deliver logoff and shutdown
///   to processes that have loaded user32; they are then simply terminated, like any program.)
mod console {
    use std::{sync::Arc, time::Duration};

    use anyhow::{Result, bail};
    use tokio::sync::Notify;
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT, SetConsoleCtrlHandler,
    };

    use super::OnceLock;

    static SHUTDOWN: OnceLock<Arc<Notify>> = OnceLock::new();

    unsafe extern "system" fn on_ctrl(kind: u32) -> i32 {
        match kind {
            CTRL_C_EVENT | CTRL_BREAK_EVENT => 1,
            CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT => {
                if let Some(shutdown) = SHUTDOWN.get() {
                    // A stored permit: works even before `serve` waits on it.
                    shutdown.notify_one();
                }
                loop {
                    std::thread::sleep(Duration::from_secs(3600));
                }
            }
            _ => 0,
        }
    }

    pub fn install_handler(shutdown: Arc<Notify>) -> Result<()> {
        if SHUTDOWN.set(shutdown).is_err() {
            bail!("console handler installed twice");
        }
        // SAFETY: `on_ctrl` is a valid handler for the life of the process.
        if unsafe { SetConsoleCtrlHandler(Some(on_ctrl), 1) } == 0 {
            bail!("SetConsoleCtrlHandler failed: {}", std::io::Error::last_os_error());
        }
        Ok(())
    }
}

/// The log's line for the state database's open: its schema, what happened, and how long the open,
/// migration and key unwrap took (E4).
fn open_line(o: &state::Opened, took: Duration) -> String {
    format!(
        "state.db open: schema {}{}{}{}, in {:.1} ms",
        o.version,
        if o.created { ", new" } else { "" },
        if o.quick_checked { ", checked after an unclean end" } else { "" },
        if o.read_only { ", read-only" } else { "" },
        took.as_secs_f64() * 1000.0
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The open line names the schema, what happened, and how long the open took (E4's open,
    /// migrate and key unwrap; the UI perf harness reads it, ui-perf-lib `supervisorOpenMs`).
    #[test]
    fn the_open_line_says_how_long_the_open_took() {
        let new = state::Opened { created: true, version: 1, ..state::Opened::default() };
        assert_eq!(open_line(&new, Duration::from_micros(12_540)), "state.db open: schema 1, new, in 12.5 ms");
        let checked = state::Opened { version: 1, quick_checked: true, ..state::Opened::default() };
        assert_eq!(open_line(&checked, Duration::from_millis(61)), "state.db open: schema 1, checked after an unclean end, in 61.0 ms");
    }

    /// The file is written, then the console host loaded and the sessions restored, and only then
    /// watched: a deletion in that time makes no change the watch could tell of.
    #[tokio::test]
    async fn an_endpoint_file_gone_before_the_watch_starts_is_put_back() {
        let state = tempfile::tempdir().unwrap();
        let ep = Endpoint { port: 1, token: "t".into(), pid: std::process::id(), started: 1 };
        endpoint::write(state.path(), &ep).unwrap();
        std::fs::remove_file(endpoint::endpoint_path(state.path())).unwrap();
        let back = async {
            while endpoint::read(state.path()).as_ref() != Some(&ep) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        tokio::select! {
            never = keep_endpoint(state.path(), &ep) => match never {},
            r = tokio::time::timeout(Duration::from_secs(5), back) => r.expect("put back"),
        }
    }
}
