use std::{
    fs, io,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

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

/// The endpoint, but only if something is actually accepting connections on its port.
pub fn read_live(state_dir: &Path) -> Option<Endpoint> {
    let ep = read(state_dir)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok()?;
    Some(ep)
}

/// Atomic write (temp file + rename) so readers never see a half-written file.
pub fn write(state_dir: &Path, ep: &Endpoint) -> io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let path = endpoint_path(state_dir);
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(ep)?)?;
    fs::rename(tmp, path)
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
        write(dir.path(), &ep(port, 1)).unwrap();
        assert_eq!(read_live(dir.path()), Some(ep(port, 1)));
        drop(listener);
        assert_eq!(read_live(dir.path()), None, "stale endpoint must not count as live");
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
