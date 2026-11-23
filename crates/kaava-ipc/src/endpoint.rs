//! The endpoint file, `supervisor.json` in the state directory: how a client finds the running
//! supervisor. Contract (the supervisor writes it, clients only read it):
//!
//! ```json
//! { "port": 52311, "token": "…", "pid": 1234, "started": 134083756123456789 }
//! ```
//!
//! - `port`: the supervisor's WebSocket port on `127.0.0.1`.
//! - `token`: the secret for the first `hello`. The file is readable by its user only.
//! - `pid`, `started`: the supervisor process and its creation time (Windows FILETIME: 100 ns
//!   ticks since 1601-01-01 UTC). Together they name one process; a pid alone may since have been
//!   reused by an unrelated program. A file without `started` (an older format) does not parse.
//!
//! The supervisor writes the file once it listens, rewrites it if it goes missing or is replaced
//! while it runs, and removes it as the last step of a graceful shutdown. Clients never delete it.
use std::{
    fmt, fs,
    io::{self, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod win;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
    pub pid: u32,
    /// The creation time of process `pid` (see [`process_started`]).
    pub started: u64,
}

/// Leaves the token out: an endpoint ends up in logs and error messages.
impl fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("port", &self.port)
            .field("token", &"<redacted>")
            .field("pid", &self.pid)
            .field("started", &self.started)
            .finish()
    }
}

pub fn endpoint_path(state_dir: &Path) -> PathBuf {
    state_dir.join("supervisor.json")
}

pub fn read(state_dir: &Path) -> Option<Endpoint> {
    let bytes = fs::read(endpoint_path(state_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The endpoint, but only if the process it names (pid *and* creation time) is still running and
/// something is accepting connections on its port. Each alone can be stale: a supervisor that
/// crashed leaves its file behind, its pid may since have been reused, and its port may since have
/// been taken by an unrelated program.
pub fn read_live(state_dir: &Path) -> Option<Endpoint> {
    let ep = read(state_dir)?;
    (process_started(ep.pid) == Some(ep.started) && port_accepts(ep.port)).then_some(ep)
}

/// Whether something accepts TCP connections on `127.0.0.1:port`.
pub fn port_accepts(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

/// The creation time of process `pid` if it is running (and ours to query): Windows FILETIME
/// ticks, the value of the endpoint's `started`. `None` for a process that has exited.
#[cfg(windows)]
pub use win::process_started;

#[cfg(not(windows))]
pub fn process_started(_pid: u32) -> Option<u64> {
    Some(0)
}

/// Atomic write (temp file + rename) so readers never see a half-written file. The file holds the
/// connection token, so on Windows it is created readable by the current user only (a protected
/// DACL with a single ACE), whatever the state directory's own permissions are; the rename keeps
/// that DACL.
pub fn write(state_dir: &Path, ep: &Endpoint) -> io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let path = endpoint_path(state_dir);
    let tmp = path.with_extension("json.tmp");
    // A leftover from a crashed write: the private file must be created fresh.
    match fs::remove_file(&tmp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = create_private(&tmp)?;
    let written = file.write_all(&serde_json::to_vec_pretty(ep)?).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = written {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::rename(tmp, path)
}

#[cfg(windows)]
use win::create_private;

#[cfg(not(windows))]
fn create_private(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
}

pub fn remove_if_owned(state_dir: &Path, pid: u32) {
    if read(state_dir).is_some_and(|ep| ep.pid == pid) {
        let _ = fs::remove_file(endpoint_path(state_dir));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn ep(port: u16, pid: u32) -> Endpoint {
        Endpoint { port, token: "tok".into(), pid, started: 5 }
    }

    /// An endpoint naming this (running) test process.
    fn me(port: u16) -> Endpoint {
        let pid = std::process::id();
        Endpoint { port, token: "tok".into(), pid, started: process_started(pid).unwrap() }
    }

    #[test]
    fn debug_output_redacts_the_token() {
        let e = Endpoint { port: 4242, token: "s3cret-t0ken".into(), pid: 77, started: 5 };
        let shown = format!("{e:?} {e:#?}");
        assert!(!shown.contains("s3cret-t0ken"), "{shown}");
        assert!(shown.contains("4242") && shown.contains("77") && shown.contains("<redacted>"), "{shown}");
    }

    #[test]
    fn write_then_read_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &ep(4242, 9)).unwrap();
        assert_eq!(read(dir.path()), Some(ep(4242, 9)));
    }

    #[test]
    fn missing_or_garbage_file_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        std::fs::write(endpoint_path(dir.path()), b"not json").unwrap();
        assert_eq!(read(dir.path()), None);
    }

    #[test]
    fn read_live_requires_a_listening_port() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        write(dir.path(), &me(port)).unwrap();
        assert_eq!(read_live(dir.path()), Some(me(port)));
        drop(listener);
        assert_eq!(read_live(dir.path()), None, "stale endpoint must not count as live");
    }

    /// The pid of a process that has exited.
    fn dead_pid() -> u32 {
        let mut child = std::process::Command::new(r"C:\Windows\System32\whoami.exe")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child.wait().unwrap();
        child.id()
    }

    #[test]
    fn read_live_requires_the_recorded_process_to_be_running() {
        // The supervisor died and something else now listens on its old port.
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        write(dir.path(), &ep(port, dead_pid())).unwrap();
        assert_eq!(read_live(dir.path()), None, "a dead supervisor's endpoint must not count as live");
    }

    #[test]
    fn read_live_requires_the_recorded_creation_time() {
        // The supervisor died and its pid now belongs to another running process (here: us).
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let reused = Endpoint { started: me(port).started - 1, ..me(port) };
        write(dir.path(), &reused).unwrap();
        assert_eq!(read_live(dir.path()), None, "a reused pid must not count as live");
        write(dir.path(), &me(port)).unwrap();
        assert_eq!(read_live(dir.path()), Some(me(port)));
    }

    #[cfg(windows)]
    #[test]
    fn process_started_is_stable_for_a_running_process_and_none_once_it_exited() {
        let pid = std::process::id();
        let first = process_started(pid).expect("this process is running");
        assert_eq!(process_started(pid), Some(first));
        assert!(first > 116_444_736_000_000_000, "{first} is not after 1970 as a FILETIME");
        assert_eq!(process_started(dead_pid()), None);

        // Exited, but still held open (here by `child`): its process object, times and pid live
        // on, yet it is not running.
        let mut child = std::process::Command::new(r"C:\Windows\System32\whoami.exe")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child.wait().unwrap();
        assert_eq!(process_started(child.id()), None, "an exited process must not count as running");
    }

    #[test]
    fn a_file_without_started_does_not_parse() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(endpoint_path(dir.path()), br#"{"port":1,"token":"t","pid":2}"#).unwrap();
        assert_eq!(read(dir.path()), None);
    }

    #[cfg(windows)]
    #[test]
    fn endpoint_file_grants_access_to_the_current_user_only() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &ep(1, 10)).unwrap();
        write(dir.path(), &ep(2, 20)).unwrap(); // replacing an existing file keeps it private too
        let sddl = win::dacl_sddl(&endpoint_path(dir.path())).unwrap();
        let me = win::current_user_sid().unwrap();
        // P: protected (nothing inherited from the directory); exactly one ACE: full access, us.
        assert_eq!(sddl, format!("D:P(A;;FA;;;{me})"));
        assert!(me.starts_with("S-1-5-21-"), "expected a user account SID, got {me}");
    }

    #[test]
    fn remove_if_owned_only_removes_for_matching_pid() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &ep(1, 100)).unwrap();
        remove_if_owned(dir.path(), 101);
        assert!(endpoint_path(dir.path()).exists(), "another pid's file must survive");
        remove_if_owned(dir.path(), 100);
        assert!(!endpoint_path(dir.path()).exists());
    }

    #[test]
    fn second_write_replaces_first_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &ep(1, 10)).unwrap();
        write(dir.path(), &ep(2, 20)).unwrap();
        assert_eq!(read(dir.path()), Some(ep(2, 20)));
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["supervisor.json"], "no .tmp file may remain");
    }

    #[test]
    fn remove_if_owned_leaves_a_garbage_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(endpoint_path(dir.path()), b"not json").unwrap();
        remove_if_owned(dir.path(), 100);
        assert!(endpoint_path(dir.path()).exists(), "an unreadable file proves no ownership");
    }
}
