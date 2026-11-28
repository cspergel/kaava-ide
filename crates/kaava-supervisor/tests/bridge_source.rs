//! Source checks for the phone companion's bridge (the plan's Task 5): the supervisor starts
//! `kaava-bridge` from `bridge_host.rs` alone, with a fixed argv; the bridge itself starts only
//! the read-only Tailscale check (Task 7, `tailscale.rs`) and never binds anything but 127.0.0.1.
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
fn the_bridge_starts_only_the_read_only_tailscale_check_and_binds_loopback_only() {
    let mut starting = Vec::new();
    for (path, text) in crate_src("kaava-bridge") {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        for spawn in ["process::Command", "Command::new", "CreateProcess", "ShellExecute"] {
            if text.contains(spawn) {
                starting.push(format!("{name}: {spawn}"));
            }
        }
        for bind in ["0.0.0.0", "UNSPECIFIED", "TcpListener::bind("] {
            if text.contains(bind) {
                assert!(text.contains(r#"TcpListener::bind(("127.0.0.1", "#) && !text.contains("0.0.0.0") && !text.contains("UNSPECIFIED"), "{} may bind beyond loopback ({bind})", path.display());
            }
        }
    }
    // Task 7: tailscale.rs alone starts a process, `tailscale` with one of its two fixed argvs.
    assert_eq!(starting, ["tailscale.rs: process::Command", "tailscale.rs: Command::new"], "a process is started elsewhere in the bridge");
    let ts = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../kaava-bridge/src/tailscale.rs")).unwrap();
    assert_eq!(ts.matches("Command::new(").count(), 1);
    assert_eq!(ts.matches(".args(").count() - ts.matches(".args()").count(), 1, "one argv given to a command");
    assert!(ts.contains("c.args(read.args())"), "the argv comes from Read alone");
    assert!(!ts.contains(".arg("), "an argument added beside Read's");
    assert!(ts.contains(r#"Read::Status => &["status", "--json"],"#) && ts.contains(r#"Read::ServeStatus => &["serve", "status", "--json"],"#), "the read-only argvs changed");
}
