//! A release build of `kaava-bridge` refuses the test-only plaintext channel, even built with the
//! `test-plaintext` feature (the plaintext code exists only with debug assertions as well): it
//! exits with an error before it listens, and writes no `bridge.json`. The release binary is built
//! here, into this target folder's own `release` profile (a minute or two the first time).
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// The build's bound, and the run's.
const BUILD: Duration = Duration::from_secs(900);
const RUN: Duration = Duration::from_secs(30);

fn wait(mut child: std::process::Child, limit: Duration, what: &str) -> std::process::Output {
    let end = Instant::now() + limit;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > end {
            let _ = child.kill();
            panic!("{what} took longer than {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn a_release_build_refuses_the_plaintext_channel() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    // The build's report goes to a file: a pipe nobody reads while waiting could fill and stall it.
    let report = tempfile::NamedTempFile::new().unwrap();
    let build = Command::new(cargo)
        .args(["build", "--release", "--bin", "kaava-bridge", "--features", "test-plaintext", "--message-format=json", "--manifest-path"])
        .arg(&manifest)
        .stdin(Stdio::null())
        .stdout(Stdio::from(report.reopen().unwrap()))
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let out = wait(build, BUILD, "the release build");
    let report = std::fs::read_to_string(report.path()).unwrap();
    assert!(out.status.success(), "the release build failed: {}", report.lines().rev().take(20).collect::<Vec<_>>().join("\n"));
    // Where cargo put it: the build's own report of the binary.
    let exe = report
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == "kaava-bridge" && m["profile"]["debug_assertions"] == false)
        .find_map(|m| m["executable"].as_str().map(PathBuf::from))
        .expect("the build named no release kaava-bridge binary");
    assert!(exe.exists(), "no release binary at {}", exe.display());
    let state = tempfile::tempdir().unwrap();
    let run = |channel: &str| {
        let mut child = Command::new(&exe).args(["--state", &state.path().to_string_lossy(), "--channel", channel]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        drop(child.stdin.take());
        wait(child, RUN, "the release bridge")
    };
    let out = run("plaintext-test");
    assert_eq!(out.status.code(), Some(2), "the release bridge ran with plaintext");
    assert!(String::from_utf8_lossy(&out.stderr).contains("for tests only"), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!state.path().join(kaava_bridge::BRIDGE_FILE).exists(), "it listened");
    // The boundary: the same release binary does start with the real channel's name (it listens,
    // then exits when its stdin closes, here at once).
    let out = run("noise");
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
}
