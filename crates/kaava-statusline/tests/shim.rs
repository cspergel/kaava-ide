//! The status-line command, run as Claude Code runs it: JSON fed on stdin, never a real `claude`.
//! Gates U5 (passed through unchanged), U8's byte identity (`--tee`, the `--then` differential) and
//! U10's whitelist (the quota forecaster plan). Every sample goes to a scratch `--dir`.

use std::{
    collections::BTreeSet,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

use serde_json::Value;

const SHIM: &str = env!("CARGO_BIN_EXE_kaava-statusline");
const STANDIN: &str = env!("CARGO_BIN_EXE_kaava-statusline-test-standin");
const MARKER: &str = "KAAVA-MARKER-7f3a";
const SESSION: &str = "3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13";

fn full() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/statusline-full.json")).unwrap()
}

/// Runs `program` with `args` and `stdin`, bounded: a run past 20 s is killed and fails the test.
fn run(program: &str, args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(program).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let bytes = stdin.to_vec();
    let feed = std::thread::spawn(move || {
        let _ = pipe.write_all(&bytes);
    });
    let pid = child.id();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let watchdog = {
        let done = done.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            while !done.load(std::sync::atomic::Ordering::SeqCst) {
                if start.elapsed() > Duration::from_secs(20) {
                    // Only the child this test started, by its pid.
                    let _ = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
                    return true;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            false
        })
    };
    let out = child.wait_with_output().unwrap();
    done.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(!watchdog.join().unwrap(), "{program} ran past 20 s");
    feed.join().unwrap();
    out
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).map(|r| r.map(|e| e.unwrap().file_name().into_string().unwrap()).collect()).unwrap_or_default();
    v.sort();
    v
}

fn key_paths(v: &Value, prefix: &str, out: &mut BTreeSet<String>) {
    if let Value::Object(m) = v {
        for (k, v) in m {
            let p = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
            out.insert(p.clone());
            key_paths(v, &p, out);
        }
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn holds(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn the_sample_holds_the_whitelist_only_with_claudes_values_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("statusline");
    let out = run(SHIM, &["--dir", d.to_str().unwrap()], &full());
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty(), "with neither --tee nor --then it prints nothing");
    assert_eq!(files(&d), [format!("{SESSION}.json")], "one file, no temporary left");
    let bytes = std::fs::read(d.join(format!("{SESSION}.json"))).unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    let mut keys = BTreeSet::new();
    key_paths(&v, "", &mut keys);
    let expected: BTreeSet<String> = [
        "v",
        "at_ms",
        "session_id",
        "model_id",
        "rate_limits",
        "rate_limits.five_hour",
        "rate_limits.five_hour.used_percentage",
        "rate_limits.five_hour.resets_at",
        "rate_limits.seven_day",
        "rate_limits.seven_day.used_percentage",
        "rate_limits.seven_day.resets_at",
        "rate_limits.spend_limit",
        "rate_limits.spend_limit.used_percentage",
        "rate_limits.spend_limit.resets_at",
        "rate_limits.spend_limit.used_usd",
        "rate_limits.spend_limit.limit_usd",
        "rate_limits.spend_limit.period",
        "context_window",
        "context_window.used_percentage",
        "context_window.context_window_size",
        "context_window.current_usage",
        "context_window.current_usage.input_tokens",
        "context_window.current_usage.output_tokens",
        "context_window.current_usage.cache_creation_input_tokens",
        "context_window.current_usage.cache_read_input_tokens",
        "cost",
        "cost.total_cost_usd",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(keys, expected, "the whitelist's keys and no other");
    for needle in [MARKER.as_bytes().to_vec(), utf16(MARKER), b"scratch".to_vec(), utf16("scratch")] {
        assert!(!holds(&bytes, &needle), "{:?} in the sample", String::from_utf8_lossy(&needle));
    }
    // U5: the numbers exactly as Claude Code gave them.
    let input: Value = serde_json::from_slice(&full()).unwrap();
    for p in ["/rate_limits/five_hour/used_percentage", "/rate_limits/five_hour/resets_at", "/rate_limits/seven_day/used_percentage", "/rate_limits/seven_day/resets_at", "/rate_limits/spend_limit/used_usd", "/context_window/used_percentage", "/cost/total_cost_usd", "/context_window/current_usage/cache_read_input_tokens"] {
        assert_eq!(v.pointer(p), input.pointer(p), "{p}");
    }
    assert_eq!(v["model_id"], "claude-opus-5-5");
    assert_eq!(v["rate_limits"]["spend_limit"]["period"], "monthly");
    // The supervisor's parse takes it (and only such a file: see the unit tests).
    let s = kaava_statusline::parse_sample(&bytes).expect("a sample");
    assert_eq!(s.rate_limits.unwrap().five_hour.unwrap().resets_at, 1_796_025_600);
}

#[test]
fn tee_copies_stdin_to_stdout_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("s");
    // Claude Code's JSON, then bytes a re-encoding would change: CR LF, a lone LF, no final newline.
    let mut input = full();
    input.extend_from_slice("\r\n\u{2028}ü😀\n\t".as_bytes());
    let out = run(SHIM, &["--dir", d.to_str().unwrap(), "--tee"], &input);
    assert!(out.status.success());
    assert_eq!(out.stdout, input, "byte for byte");
    assert!(out.stderr.is_empty());
    assert!(files(&d).is_empty(), "JSON followed by more is not JSON: no sample");
    let out = run(SHIM, &["--dir", d.to_str().unwrap(), "--tee"], &full());
    assert_eq!(out.stdout, full());
    assert_eq!(files(&d), [format!("{SESSION}.json")]);
    let out = run(SHIM, &["--tee"], b"");
    assert!(out.status.success() && out.stdout.is_empty(), "empty in, empty out");
}

/// The user's command, alone and behind `--then`: the same stdout, stderr and exit code, and (as
/// the stand-in prints it back) the same stdin and arguments.
#[test]
fn then_is_the_users_command_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("s");
    let args = ["two words", "a\"quote", "trailing\\", "ü", "--exit=3", "--tee", ""];
    for input in [full(), b"not json\r\n\xff".to_vec(), Vec::new()] {
        let alone = run(STANDIN, &args, &input);
        let mut shim_args = vec!["--dir", d.to_str().unwrap(), "--then", STANDIN];
        shim_args.extend(args);
        let behind = run(SHIM, &shim_args, &input);
        assert_eq!(behind.stdout, alone.stdout, "stdout");
        assert_eq!(behind.stderr, alone.stderr, "stderr");
        assert_eq!(behind.status.code(), Some(3));
        assert_eq!(alone.status.code(), Some(3));
        assert!(input.is_empty() || holds(&alone.stdout, &input), "the stand-in echoes its stdin");
    }
    assert_eq!(files(&d), [format!("{SESSION}.json")], "a sample from the JSON run only");
    let ok = run(SHIM, &["--dir", d.to_str().unwrap(), "--then", STANDIN, "--exit=0"], &full());
    assert_eq!(ok.status.code(), Some(0));
    let big = run(SHIM, &["--dir", d.to_str().unwrap(), "--then", STANDIN, "--exit=-1073741510"], b"{}");
    assert_eq!(big.status.code(), Some(-1_073_741_510), "a 32-bit exit code (STATUS_CONTROL_C_EXIT) whole");
}

#[test]
fn then_a_command_that_cannot_start_exits_127_and_still_records() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("s");
    let out = run(SHIM, &["--dir", d.to_str().unwrap(), "--then", "C:/no/such/kaava-program.exe"], &full());
    assert_eq!(out.status.code(), Some(127));
    assert!(out.stdout.is_empty());
    assert_eq!(files(&d), [format!("{SESSION}.json")]);
}

#[test]
fn a_session_id_that_is_not_a_plain_name_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path().join("s");
    for id in ["../escape", "a/b", "C:x", "", "con.txt", "NUL"] {
        let input = serde_json::json!({ "session_id": id, "rate_limits": { "five_hour": { "used_percentage": 1, "resets_at": 2 } } }).to_string();
        let out = run(SHIM, &["--dir", d.to_str().unwrap()], input.as_bytes());
        assert!(out.status.success());
    }
    assert!(files(&d).is_empty() && files(dir.path()).is_empty(), "{:?}", files(dir.path()));
}

#[test]
fn bad_arguments_exit_2_and_say_how() {
    for args in [&["--frobnicate"][..], &["--dir"], &["--then"], &["--tee", "--tee"], &["--tee", "--then", "x"]] {
        let out = run(SHIM, args, b"{}");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("usage:"));
    }
}
