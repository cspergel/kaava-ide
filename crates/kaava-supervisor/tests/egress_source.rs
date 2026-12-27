//! Gate N1's source half (B2.8; no telemetry, ever): the supervisor's only way out to another
//! machine is `src/notify/egress.rs`. No other source file of the supervisor, its protocol crate or
//! the desktop's Rust side names an HTTP client, opens a socket to anywhere, or resolves a name.
//! The loopback connections that exist are named here one by one ([`ALLOWED`]), each by its own
//! code with the address in it: any other connection, in the same file too, fails.

use std::path::{Path, PathBuf};

/// What would reach the network.
const NEEDLES: &[&str] = &["reqwest", "hyper", "ureq", "TcpStream::connect", "TcpStream::connect_timeout", "UdpSocket", "connect_async", "WinHttp", "InternetOpen", "ToSocketAddrs", "lookup_host", "native_tls", "schannel", "tauri_plugin_http"];

/// The loopback ones: the file, the exact code (its lines without their indent), and why it is there.
/// Each excuses one place, and one that is gone from its file fails the test.
const ALLOWED: &[(&str, &str, &str)] = &[
    ("kaava-supervisor/src/main.rs", "use tokio_tungstenite::{connect_async, tungstenite::Message};", "`kaava-supervisor stop`: the import"),
    ("kaava-supervisor/src/main.rs", r#"connect_async(format!("ws://127.0.0.1:{}", ep.port))"#, "`kaava-supervisor stop`, to the running supervisor"),
    ("kaava-supervisor/src/bin/kaava-echo-bench.rs", r#"TcpStream::connect(("127.0.0.1", port))"#, "the echo bench, to a local supervisor"),
    ("kaava-supervisor/src/notify/win_toast.rs", "TcpStream::connect(listener.local_addr().unwrap())", "its test of the connection-owner lookup, to its own listener on 127.0.0.1:0"),
    ("kaava-supervisor/src/hook_intake.rs", "TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_millis(200))", "the hook intake wakes its own listening thread to stop it"),
    ("kaava-supervisor/src/hook_intake.rs", r#"let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();"#, "its tests: a post to the intake under test"),
    ("kaava-supervisor/src/hook_intake.rs", r#"let mut c = TcpStream::connect(("127.0.0.1", intake.port())).unwrap();"#, "its tests: a raw request to the intake under test"),
    ("kaava-supervisor/src/hook_intake.rs", r#"let mut stuck = TcpStream::connect(("127.0.0.1", intake.port())).unwrap();"#, "its tests: a client that never finishes"),
    ("kaava-supervisor/src/hook_intake.rs", "TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300))", "its tests: the stopped intake's port is closed"),
    ("kaava-supervisor/src/hook_hub.rs", "TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300))", "its tests: a post to the intake under test"),
    ("kaava-ipc/src/endpoint.rs", "let addr = SocketAddr::from(([127, 0, 0, 1], port));\nTcpStream::connect_timeout(&addr, Duration::from_millis(300))", "whether a supervisor listens on its port"),
    ("kaava-hook/src/main.rs", "let addr = SocketAddr::from(([127, 0, 0, 1], tab.port));\nlet mut c = TcpStream::connect_timeout(&addr, CONNECT).ok()?;", "the hook forwarder, to the supervisor's intake"),
];

/// The names of what would reach the network in `rel`'s `text`, [`ALLOWED`]'s places left out;
/// and [`ALLOWED`]'s places that are not in it.
fn network_code(rel: &str, text: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    let mut text = text.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    let mut gone = Vec::new();
    for (_, code, _) in ALLOWED.iter().filter(|(f, ..)| *f == rel) {
        match text.find(code) {
            Some(i) => text.replace_range(i..i + code.len(), ""),
            None => gone.push(*code),
        }
    }
    (NEEDLES.iter().copied().filter(|n| hits(&text, n)).collect(), gone)
}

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
    for dir in ["kaava-supervisor/src", "kaava-ipc/src", "kaava-statusline/src", "kaava-hook/src", "kaava-hook-record/src", "../apps/desktop/src-tauri/src"] {
        rust_files(&crates.join(dir), &mut files);
    }
    assert!(files.len() > 50, "the walk found only {} files", files.len());
    let (mut found, mut gone) = (Vec::new(), Vec::new());
    let mut egress_has_client = false;
    for f in &files {
        let rel = f.strip_prefix(crates).unwrap_or(f).to_string_lossy().replace('\\', "/");
        let text = std::fs::read_to_string(f).unwrap();
        let (names, missing) = network_code(&rel, &text);
        gone.extend(missing.iter().map(|c| format!("{rel}: {c}")));
        if rel == EGRESS {
            egress_has_client = names.contains(&"reqwest");
        } else {
            found.extend(names.iter().map(|n| format!("{rel}: {n}")));
        }
    }
    for (file, ..) in ALLOWED {
        assert!(files.iter().any(|f| f.ends_with(file.rsplit('/').next().unwrap())), "{file} was not walked");
    }
    assert!(gone.is_empty(), "allowed places no longer in the code (take them off the list): {gone:?}");
    assert!(found.is_empty(), "network code outside notify/egress.rs: {found:?}");
    assert!(egress_has_client, "the walk never saw the egress module's client: the test would pass on nothing");
}

/// An allowed place excuses itself alone: the same file's next connection, a second copy of the
/// allowed one, and the allowed one with another address are each found.
#[test]
fn an_allowed_place_excuses_nothing_else() {
    for (file, code, _) in ALLOWED {
        let all: String = ALLOWED.iter().filter(|(f, ..)| f == file).map(|(_, c, _)| format!("    {c}\n")).collect();
        assert_eq!(network_code(file, &all), (vec![], vec![]), "{file}");
        assert!(!network_code(file, &format!("{all}{code}\n")).0.is_empty(), "{file}: a second copy of {code}");
        assert!(!network_code("kaava-supervisor/src/other.rs", code).0.is_empty(), "{code} in another file");
        for (other, needle) in [(r#"TcpStream::connect("example.com:443")"#, "TcpStream::connect"), ("TcpStream::connect_timeout(&far, T)", "TcpStream::connect_timeout"), ("connect_async(url)", "connect_async"), ("reqwest::get(url)", "reqwest")] {
            assert_eq!(network_code(file, &format!("{all}let x = {other};\n")).0, [needle], "{file}: {other}");
        }
        for (here, far) in [("127.0.0.1", "10.0.0.1"), ("[127, 0, 0, 1]", "[10, 0, 0, 1]")] {
            if code.contains(here) {
                let moved = all.replacen(code, &code.replace(here, far), 1);
                let (names, gone) = network_code(file, &moved);
                assert!(!names.is_empty() && gone == [*code], "{file}: {code} to {far}");
            }
        }
    }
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
    let needles = ["reqwest", "ureq", "TcpStream::connect", "TcpStream::connect_timeout", "UdpSocket", "connect_async", "WinHttp", "InternetOpen", "lookup_host", "native_tls", "schannel", "client::conn", "hyper_util::client", "HttpConnector"];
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
