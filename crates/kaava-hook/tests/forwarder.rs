//! The built forwarder against a listener the test owns (M8 S0).
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-hook");

struct Run {
    code: Option<i32>,
    out: Vec<u8>,
    err: Vec<u8>,
    took: Duration,
}

fn run(exe: &Path, vars: &[(&str, String)], stdin: &[u8]) -> Run {
    let mut c = Command::new(exe);
    c.env_remove("KAAVA_HOOK_PORT").env_remove("KAAVA_HOOK_TOKEN").env_remove("KAAVA_SESSION_ID").env_remove("KAAVA_HOOK_TEST_PANIC");
    for (k, v) in vars {
        c.env(k, v);
    }
    let t = Instant::now();
    let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let data = stdin.to_vec();
    let w = std::thread::spawn(move || {
        let _ = input.write_all(&data);
    });
    let out = child.wait_with_output().unwrap();
    let _ = w.join();
    Run { code: out.status.code(), out: out.stdout, err: out.stderr, took: t.elapsed() }
}

fn tab(port: u16) -> Vec<(&'static str, String)> {
    vec![("KAAVA_HOOK_PORT", port.to_string()), ("KAAVA_SESSION_ID", "5".into()), ("KAAVA_HOOK_TOKEN", "abc123".into())]
}

/// A listener that answers `200` with `answer` and hands over (head, body) of one request.
fn listener(answer: &'static str) -> (u16, mpsc::Receiver<(String, Vec<u8>)>) {
    let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 65536];
        let (head, len) = loop {
            let n = c.read(&mut chunk).unwrap();
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..i]).into_owned();
                let len: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                buf.drain(..i + 4);
                break (head, len);
            }
        };
        while buf.len() < len {
            let n = c.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let _ = write!(c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
        let _ = tx.send((head, buf));
    });
    (port, rx)
}

#[test]
fn outside_kaava_it_reads_nothing_and_exits_0() {
    let r = run(Path::new(EXE), &[], br#"{"hook_event_name":"Stop"}"#);
    assert_eq!(r.code, Some(0));
    assert!(r.out.is_empty() && r.err.is_empty());
    assert!(r.took < Duration::from_millis(500), "{:?}", r.took);
}

#[test]
fn in_a_tab_it_posts_the_body_untouched_with_its_headers() {
    let (port, rx) = listener("{\"x\":1}");
    let body = "{\"hook_event_name\":\"PostToolUse\",\"tool_input\":{\"file_path\":\"C:\\\\w\\\\caf\u{e9} \u{6e2c}.rs\",\"s\":\"\\u0041\"}}";
    let r = run(Path::new(EXE), &tab(port), body.as_bytes());
    assert_eq!(r.code, Some(0));
    let (head, got) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(got, body.as_bytes(), "bytes in equal bytes out");
    for want in ["POST /hook/5 ", "X-Kaava-Token: abc123", "X-Kaava-Hook: 1", "X-Kaava-Plugin: 0.1.1", "X-Kaava-Pid: "] {
        assert!(head.contains(want), "{want} in {head}");
    }
    assert!(!head.contains("X-Kaava-Cut"));
    // Must fail if it echoes: whatever answered, nothing reaches Claude Code through stdout.
    assert!(r.out.is_empty(), "the answer is never printed: {:?}", String::from_utf8_lossy(&r.out));
    assert!(r.err.is_empty());
}

#[test]
fn a_two_megabyte_body_is_cut_and_marked() {
    let (port, rx) = listener("");
    let mut body = br#"{"hook_event_name":"PreToolUse","tool_input":{"content":""#.to_vec();
    body.extend(std::iter::repeat_n(b'a', 2 * 1024 * 1024));
    body.extend_from_slice(b"\"}}");
    let r = run(Path::new(EXE), &tab(port), &body);
    assert_eq!(r.code, Some(0));
    let (head, got) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(got.len(), 256 * 1024);
    assert_eq!(&got[..], &body[..256 * 1024]);
    assert!(head.contains("X-Kaava-Cut: 1"));
}

#[test]
fn a_gone_supervisor_costs_at_most_300_ms() {
    // A port that was free a moment ago: nothing listens.
    let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let r = run(Path::new(EXE), &tab(port), br#"{"hook_event_name":"Stop"}"#);
    assert_eq!(r.code, Some(0));
    assert!(r.out.is_empty() && r.err.is_empty());
    assert!(r.took < Duration::from_millis(600), "{:?} (the 250 ms connect cap, plus a process start)", r.took);
}

#[test]
fn a_slow_answer_ends_at_the_timeout() {
    let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    let hold = std::thread::spawn(move || {
        let (c, _) = l.accept().unwrap();
        std::thread::sleep(Duration::from_secs(4));
        drop(c);
    });
    let r = run(Path::new(EXE), &tab(port), br#"{"hook_event_name":"Stop"}"#);
    assert_eq!(r.code, Some(0));
    assert!(r.out.is_empty() && r.err.is_empty());
    assert!(r.took < Duration::from_secs(2), "{:?}", r.took);
    let _ = hold.join();
}

#[test]
fn it_runs_from_a_folder_with_spaces_and_other_alphabets() {
    let dir: PathBuf = std::env::temp_dir().join(format!("kaava h\u{f6}\u{f6}k \u{6e2c}\u{8a66} {}", std::process::id())).join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("kaava-hook.exe");
    std::fs::copy(EXE, &exe).unwrap();
    let (port, rx) = listener("");
    let r = run(&exe, &tab(port), br#"{"hook_event_name":"Stop"}"#);
    assert_eq!(r.code, Some(0));
    assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

/// Must fail without the catch: a panic would print to stderr and exit 101.
#[test]
fn a_forced_panic_is_still_exit_0_and_silent() {
    let mut vars = tab(1);
    vars.push(("KAAVA_HOOK_TEST_PANIC", "1".into()));
    let r = run(Path::new(EXE), &vars, b"{}");
    assert_eq!(r.code, Some(0));
    assert!(r.out.is_empty() && r.err.is_empty(), "{}", String::from_utf8_lossy(&r.err));
}

/// Must fail: a token that would add a header is never sent (no connection is made).
#[test]
fn a_token_with_a_newline_is_never_sent() {
    let l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    l.set_nonblocking(true).unwrap();
    let vars = vec![("KAAVA_HOOK_PORT", port.to_string()), ("KAAVA_SESSION_ID", "5".into()), ("KAAVA_HOOK_TOKEN", "ab\nX-Evil: 1".into())];
    let r = run(Path::new(EXE), &vars, b"{}");
    assert_eq!(r.code, Some(0));
    std::thread::sleep(Duration::from_millis(100));
    assert!(l.accept().is_err(), "no connection was made");
}

/// `plugin.json`'s version is the forwarder's.
#[test]
fn the_plugins_version_is_the_forwarders() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugin/claude-plugin");
    let p: serde_json_lite::Plugin = serde_json_lite::read(&root.join("kaava-events/.claude-plugin/plugin.json"));
    assert_eq!(p.version, "0.1.1");
    let src = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs")).unwrap();
    assert!(src.contains(&format!("pub const VERSION: &str = \"{}\";", p.version)));
}

/// The files Claude is given, and the forwarder's source: what the version stands for (M8 S3).
/// Kaava refreshes the user's copy only when the version rises, so a change to any of these
/// without a higher version would never reach anyone.
const PLUGIN_FILES: &[&str] = &[
    "plugin/claude-plugin/.claude-plugin/marketplace.json",
    "plugin/claude-plugin/kaava-events/.claude-plugin/plugin.json",
    "plugin/claude-plugin/kaava-events/hooks/hooks.json",
    "crates/kaava-hook/src/main.rs",
];

/// Each version and the hash of its files (`tree_hash`). A new version adds a line; a line is
/// never changed.
const RECORDED: &[(&str, u64)] = &[("0.1.0", 0x8358_413d_8aa3_b00c), ("0.1.1", 0x233c_55a4_c1a7_d544)];

/// FNV-1a over each file's path and its text with CRLF read as LF (git's checkout may turn either
/// into the other), in the order above.
fn tree_hash(read: impl Fn(&str) -> String) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for &x in b {
            h ^= u64::from(x);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for f in PLUGIN_FILES {
        eat(f.as_bytes());
        eat(&[0]);
        eat(read(f).replace("\r\n", "\n").as_bytes());
        eat(&[0]);
    }
    h
}

fn repo_file(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel)).unwrap()
}

/// Must fail: a plugin file (or the forwarder's source) changed while `plugin.json`'s version did
/// not, so Kaava would never refresh the user's copy.
#[test]
fn changing_a_plugin_file_without_its_version_fails() {
    let version = serde_json_lite::read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugin/claude-plugin/kaava-events/.claude-plugin/plugin.json")).version;
    let now = tree_hash(repo_file);
    let recorded = RECORDED.iter().find(|(v, _)| *v == version).map(|(_, h)| *h);
    assert_eq!(recorded, Some(now), "the plugin's files changed without a new version: raise `plugin.json`'s version (and `VERSION`), then record (\"{version}\", {now:#x}) in RECORDED");
}

/// The hash sees one changed byte, and CRLF or LF alone changes nothing.
#[test]
fn the_tree_hash_sees_a_change_and_ignores_line_ends() {
    let base = tree_hash(repo_file);
    assert_ne!(tree_hash(|f| if f.ends_with("hooks.json") { repo_file(f).replacen("async", "asynx", 1) } else { repo_file(f) }), base);
    assert_eq!(tree_hash(|f| repo_file(f).replace("\r\n", "\n").replace('\n', "\r\n")), base);
}

/// The forwarder is std only, so its test reads JSON by hand: just the version field.
mod serde_json_lite {
    pub struct Plugin {
        pub version: String,
    }
    pub fn read(path: &std::path::Path) -> Plugin {
        let t = std::fs::read_to_string(path).unwrap();
        let at = t.find("\"version\"").unwrap();
        let rest = &t[at + 9..];
        let start = rest.find('"').unwrap() + 1;
        let end = start + rest[start..].find('"').unwrap();
        Plugin { version: rest[start..end].to_owned() }
    }
}
