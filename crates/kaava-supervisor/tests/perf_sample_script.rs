//! Runs the tests of the CPU/memory sampler's pure functions (`scripts/perf-lib.tests.ps1`:
//! process-tree attribution with pid reuse, CPU deltas, group totals, budget checks).
use std::{path::Path, process::Command};

#[test]
fn perf_sample_attribution_and_cpu_math() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/perf-lib.tests.ps1");
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let powershell = Path::new(&root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let out = Command::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .output()
        .expect("run Windows PowerShell");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "perf-lib tests failed:\n{text}");
    assert!(text.contains("all perf-lib tests passed"), "{text}");
}
