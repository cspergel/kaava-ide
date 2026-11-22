use std::{
    fs,
    io::{self, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

#[cfg(windows)]
mod win;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

pub fn endpoint_path(state_dir: &Path) -> PathBuf {
    state_dir.join("supervisor.json")
}

pub fn read(state_dir: &Path) -> Option<Endpoint> {
    let bytes = fs::read(endpoint_path(state_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The endpoint, but only if the process it names is still running and something is accepting
/// connections on its port. Either alone can be stale: a supervisor that crashed leaves its file
/// behind, and its port may since have been taken by an unrelated program.
pub fn read_live(state_dir: &Path) -> Option<Endpoint> {
    let ep = read(state_dir)?;
    if !process_running(ep.pid) {
        return None;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok()?;
    Some(ep)
}

#[cfg(windows)]
use win::process_running;

#[cfg(not(windows))]
fn process_running(_pid: u32) -> bool {
    true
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
        Endpoint { port, token: "tok".into(), pid }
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
        let me = std::process::id();
        write(dir.path(), &ep(port, me)).unwrap();
        assert_eq!(read_live(dir.path()), Some(ep(port, me)));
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
