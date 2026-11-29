//! `kaava-test-fake-edge`: a stand-in for `msedge.exe` in Capture's tests (tests/capture_e2e.rs;
//! the change-request plan, CM7 and CM8). Copied by a test as `msedge.exe` into a folder of its
//! own; never a browser, never a window. It appends `start <pid> <argv>` and whether its
//! `--user-data-dir` was there to `fake-edge.log` beside itself, then, per `fake-edge.mode` beside
//! itself:
//! - `ok` (or none): writes a PNG header of `--window-size` to `--screenshot` and exits 0;
//! - `hang`: sleeps (the 20 s kill's case);
//! - `noimage`: exits 0 writing nothing;
//! - `big <bytes>`: as `ok`, the image that many bytes;
//! - `connect <addr>`: opens a TCP connection to `<addr>` and holds it 3 s, then writes the image
//!   (CM7's case: a connection that isn't to 127.0.0.1).
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let here = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let flag = |name: &str| args.iter().find_map(|a| a.strip_prefix(&format!("--{name}=")).map(str::to_owned));
    let profile = flag("user-data-dir");
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(here.join("fake-edge.log")).unwrap();
    writeln!(log, "start {} profile_there={} {:?}", std::process::id(), profile.as_deref().is_some_and(|p| std::path::Path::new(p).is_dir()), args).unwrap();
    drop(log);
    let mode = std::fs::read_to_string(here.join("fake-edge.mode")).unwrap_or_default();
    let mode = mode.trim();
    if mode == "hang" {
        std::thread::sleep(std::time::Duration::from_secs(120));
        return;
    }
    if mode == "noimage" {
        return;
    }
    let _held = mode.strip_prefix("connect ").map(|addr| {
        let s = std::net::TcpStream::connect(addr.trim()).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(3));
        s
    });
    let (w, h) = flag("window-size").and_then(|s| s.split_once(',').map(|(w, h)| (w.parse::<u32>().unwrap_or(1), h.parse::<u32>().unwrap_or(1)))).unwrap_or((1, 1));
    if let Some(shot) = flag("screenshot") {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b.extend([8, 6, 0, 0, 0]);
        b.extend(b"MARKER-captured-page");
        // `big <bytes>`: an image that large (the 64 MiB a project's case).
        if let Some(n) = mode.strip_prefix("big ").and_then(|n| n.trim().parse::<usize>().ok()) {
            b.resize(n, 0);
        }
        std::fs::write(shot, b).unwrap();
    }
}
