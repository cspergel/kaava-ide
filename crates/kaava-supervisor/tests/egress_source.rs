//! Gate N1's source half (B2.8; no telemetry, ever): the supervisor's only way out to another
//! machine is `src/notify/egress.rs`. No other source file of the supervisor, its protocol crate or
//! the desktop's Rust side names an HTTP client, opens a socket to anywhere, or resolves a name.
//! The two loopback connections that exist are named here, file by file: `kaava-supervisor stop`
//! (to the running supervisor, `ws://127.0.0.1`) and the echo bench (to a local supervisor); and
//! the Windows notification's test of its connection-owner lookup (`notify/win_toast.rs`, in its
//! `#[cfg(test)]` module only: a listener on 127.0.0.1:0 and a connection to it).

use std::path::{Path, PathBuf};

/// What would reach the network.
const NEEDLES: &[&str] = &["reqwest", "hyper", "ureq", "TcpStream::connect", "UdpSocket", "connect_async", "WinHttp", "InternetOpen", "ToSocketAddrs", "lookup_host", "native_tls", "schannel", "tauri_plugin_http"];

/// The loopback ones, by file and needle.
const ALLOWED: &[(&str, &str)] = &[("kaava-supervisor/src/main.rs", "connect_async"), ("kaava-supervisor/src/bin/kaava-echo-bench.rs", "TcpStream::connect"), ("kaava-supervisor/src/notify/win_toast.rs", "TcpStream::connect")];

/// The one file allowed an HTTP client.
const EGRESS: &str = "kaava-supervisor/src/notify/egress.rs";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Needles as code, not as words in comments: `hyperlink` is the engine's, not `hyper`.
fn hits(text: &str, needle: &str) -> bool {
    text.lines().filter(|l| !l.trim_start().starts_with("//")).any(|l| {
        l.match_indices(needle).any(|(i, _)| {
            let after = l[i + needle.len()..].chars().next();
            let before = l[..i].chars().next_back();
            !after.is_some_and(|c| c.is_alphanumeric() || c == '_') && !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
    })
}

#[test]
fn only_the_egress_module_reaches_the_network() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for dir in ["kaava-supervisor/src", "kaava-ipc/src", "kaava-statusline/src", "../apps/desktop/src-tauri/src"] {
        rust_files(&crates.join(dir), &mut files);
    }
    assert!(files.len() > 50, "the walk found only {} files", files.len());
    let mut found = Vec::new();
    let mut egress_has_client = false;
    for f in &files {
        let rel = f.strip_prefix(crates).unwrap_or(f).to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        for n in NEEDLES {
            if !hits(&text, n) {
                continue;
            }
            if rel == EGRESS {
                egress_has_client |= *n == "reqwest";
                continue;
            }
            if !ALLOWED.contains(&(rel.as_str(), *n)) {
                found.push(format!("{rel}: {n}"));
            }
        }
    }
    assert!(found.is_empty(), "network code outside notify/egress.rs: {found:?}");
    assert!(egress_has_client, "the walk never saw the egress module's client: the test would pass on nothing");
}

/// The manifests agree: only the supervisor depends on an HTTP client, and only with Windows' TLS.
#[test]
fn only_the_supervisor_asks_for_an_http_client() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let sup = std::fs::read_to_string(crates.join("kaava-supervisor/Cargo.toml")).unwrap();
    let line = sup.lines().find(|l| l.starts_with("reqwest")).expect("the supervisor's reqwest line");
    assert!(line.contains("default-features = false") && line.contains("native-tls-no-alpn") && !line.contains("rustls") && !line.contains("http2"), "{line}");
    for other in ["kaava-ipc/Cargo.toml", "kaava-statusline/Cargo.toml", "../apps/desktop/src-tauri/Cargo.toml"] {
        let text = std::fs::read_to_string(crates.join(other)).unwrap();
        for n in ["reqwest", "ureq", "hyper", "tauri-plugin-http"] {
            assert!(!text.lines().any(|l| l.trim_start().starts_with(n)), "{other} depends on {n}");
        }
    }
}

/// Web Push (the phone companion plan, Task 10) goes through `notify/egress.rs` too: the bridge
/// has no HTTP client of its own. Its only outward connection is its loopback one to the supervisor
/// (`supervisor.rs`, `ws://127.0.0.1`), and its manifest asks for no client crate (hyper only with
/// `server`).
#[test]
fn the_bridge_has_no_http_client_of_its_own() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    rust_files(&crates.join("kaava-bridge/src"), &mut files);
    assert!(files.len() > 8, "the walk found only {} files", files.len());
    let needles = ["reqwest", "ureq", "TcpStream::connect", "UdpSocket", "connect_async", "WinHttp", "InternetOpen", "lookup_host", "native_tls", "schannel", "client::conn", "hyper_util::client", "HttpConnector"];
    let mut found = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(crates).unwrap_or(f).to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        for n in needles {
            if hits(&text, n) && !(rel == "kaava-bridge/src/supervisor.rs" && n == "connect_async") {
                found.push(format!("{rel}: {n}"));
            }
        }
    }
    assert!(found.is_empty(), "network code in the bridge: {found:?}");
    let manifest = std::fs::read_to_string(crates.join("kaava-bridge/Cargo.toml")).unwrap();
    for l in manifest.lines().map(str::trim_start) {
        assert!(!["reqwest", "ureq", "native-tls", "rustls"].iter().any(|n| l.starts_with(n)), "the bridge asks for {l}");
        if l.starts_with("hyper ") || l.starts_with("hyper=") {
            assert!(l.contains(r#"features = ["server", "http1"]"#) && !l.contains("client"), "{l}");
        }
        if l.starts_with("hyper-util") {
            assert!(!l.contains("client"), "{l}");
        }
    }
}
