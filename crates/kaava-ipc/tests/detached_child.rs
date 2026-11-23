//! What a detached supervisor inherits from its launcher. Needs real processes, so this binary
//! plays three roles (`harness = false`):
//! - no role arg, no `KAAVA_TEST_SLEEPER`: the test driver (what `cargo test` runs);
//! - `--kaava-role=parent <state_dir> <exe>`: a launcher that calls `ensure_supervisor` and exits;
//! - `KAAVA_TEST_SLEEPER` set (inherited from the parent): a long-lived fake supervisor.

use std::{
    fs,
    io::Read,
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use kaava_ipc::{Endpoint, endpoint, launcher::ensure_supervisor, paths};

const SLEEPER_ENV: &str = "KAAVA_TEST_SLEEPER";
const SLEEP: Duration = Duration::from_secs(8);
const WHOAMI: &str = r"C:\Windows\System32\whoami.exe";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("--kaava-role=parent") => parent(&args[2], &args[3], false),
        Some("--kaava-role=parent-in-job") => parent(&args[2], &args[3], true),
        _ if std::env::var_os(SLEEPER_ENV).is_some() => sleeper(),
        _ => {
            let filter = args.iter().skip(1).find(|a| !a.starts_with('-'));
            let tests: [(&str, fn()); 2] = [
                ("supervisor_does_not_hold_launcher_stdout_open", launcher_stdout_reaches_eof_while_child_runs),
                ("breakaway_fallback_is_logged", breakaway_fallback_is_logged),
            ];
            for (name, test) in tests {
                if filter.is_some_and(|f| !name.contains(f.as_str())) {
                    continue;
                }
                println!("test {name} ...");
                test();
                println!("test {name} ... ok");
            }
        }
    }
}

/// Launcher role: start the supervisor, report, exit at once.
fn parent(state_dir: &str, exe: &str, in_job: bool) {
    if in_job {
        put_self_in_job_without_breakaway();
    }
    let res = ensure_supervisor(Path::new(state_dir), Path::new(exe), Duration::from_secs(5));
    println!("{}", if res.is_ok() { "ok" } else { "err" });
    eprintln!("parent: {res:?}");
}

/// Fake supervisor: record cwd, publish a live endpoint, then stay alive.
fn sleeper() {
    let state_dir = paths::state_dir().expect("KAAVA_STATE_DIR set by the launcher");
    fs::write(state_dir.join("sleeper.cwd"), std::env::current_dir().unwrap().to_string_lossy().as_bytes())
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let pid = std::process::id();
    let ep = Endpoint {
        port: listener.local_addr().unwrap().port(),
        token: "t".into(),
        pid,
        started: endpoint::process_started(pid).unwrap(),
    };
    endpoint::write(&state_dir, &ep).unwrap();
    thread::sleep(SLEEP);
}

/// Kills the fake supervisor even when an assertion fails.
struct KillSleeper(PathBuf);
impl Drop for KillSleeper {
    fn drop(&mut self) {
        if let Some(ep) = endpoint::read(&self.0) {
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &ep.pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn launcher_stdout_reaches_eof_while_child_runs() {
    let state = tempfile::tempdir().unwrap();
    let _kill = KillSleeper(state.path().to_path_buf());
    let me = std::env::current_exe().unwrap();

    let start = Instant::now();
    let mut parent = Command::new(&me)
        .args(["--kaava-role=parent", &state.path().to_string_lossy(), &me.to_string_lossy()])
        .env(SLEEPER_ENV, "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = parent.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.read_to_string(&mut out);
        let _ = tx.send(out);
    });

    let out = rx.recv_timeout(Duration::from_millis(1500));
    let elapsed = start.elapsed();
    println!("  launcher stdout EOF after {elapsed:?}");
    let out = out.unwrap_or_else(|_| {
        panic!("launcher's stdout still open after {elapsed:?}: the supervisor inherited the pipe")
    });
    assert!(parent.wait().unwrap().success());
    assert_eq!(out.trim(), "ok", "ensure_supervisor should succeed against the fake supervisor");
    assert!(endpoint::read_live(state.path()).is_some(), "fake supervisor must still be running at EOF");

    let cwd = fs::read_to_string(state.path().join("sleeper.cwd")).unwrap();
    assert_eq!(
        fs::canonicalize(&cwd).unwrap(),
        fs::canonicalize(state.path()).unwrap(),
        "supervisor's working directory should be the state dir"
    );
}

fn breakaway_fallback_is_logged() {
    let state = tempfile::tempdir().unwrap();
    let me = std::env::current_exe().unwrap();
    // The exe exits at once, so ensure_supervisor fails; only the spawn path matters here.
    let status = Command::new(&me)
        .args(["--kaava-role=parent-in-job", &state.path().to_string_lossy(), WHOAMI])
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let log = fs::read_to_string(state.path().join("supervisor.log")).unwrap();
    assert!(log.contains("CREATE_BREAKAWAY_FROM_JOB") && log.contains("os error 5"), "log: {log:?}");
}

/// Joins a fresh job that does not allow breakaway, so `CREATE_BREAKAWAY_FROM_JOB` is denied.
fn put_self_in_job_without_breakaway() {
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        assert!(!job.is_null(), "CreateJobObjectW failed");
        assert!(AssignProcessToJobObject(job, GetCurrentProcess()) != 0, "AssignProcessToJobObject failed");
    }
}
