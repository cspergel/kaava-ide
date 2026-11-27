//! Source checks for the phone companion's bridge (the plan's Task 5): the supervisor starts
//! `kaava-bridge` from `bridge_host.rs` alone, with a fixed argv; the bridge itself starts no
//! process at all and never binds anything but 127.0.0.1.
use std::path::{Path, PathBuf};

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

fn crate_src(name: &str) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name).join("src"), &mut files);
    assert!(!files.is_empty(), "no sources for {name}");
    files.into_iter().map(|p| (p.clone(), std::fs::read_to_string(&p).unwrap())).collect()
}

#[test]
fn only_the_bridge_host_starts_the_bridge_with_a_fixed_argv() {
    let mut naming = Vec::new();
    for (path, text) in crate_src("kaava-supervisor") {
        if text.contains("\"kaava-bridge.exe\"") || text.contains("tokio::process::Command") {
            naming.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    assert_eq!(naming, ["bridge_host.rs"], "the bridge (or a tokio process) is started elsewhere too");
    let host = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/bridge_host.rs")).unwrap();
    // The one argv: `--state <dir>`, nothing from a client.
    assert_eq!(host.matches(".arg(").count(), 2, "the bridge's argv changed");
    assert!(host.contains(r#".arg("--state").arg(&config.state_dir)"#));
    assert!(!host.contains(".args("), "an argv list from elsewhere");
}

#[test]
fn the_bridge_starts_no_process_and_binds_loopback_only() {
    for (path, text) in crate_src("kaava-bridge") {
        for spawn in ["process::Command", "Command::new", "CreateProcess", "ShellExecute"] {
            assert!(!text.contains(spawn), "{} starts a process ({spawn})", path.display());
        }
        for bind in ["0.0.0.0", "UNSPECIFIED", "TcpListener::bind("] {
            if text.contains(bind) {
                assert!(text.contains(r#"TcpListener::bind(("127.0.0.1", "#) && !text.contains("0.0.0.0") && !text.contains("UNSPECIFIED"), "{} may bind beyond loopback ({bind})", path.display());
            }
        }
    }
}
