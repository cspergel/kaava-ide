//! Build and test facts (the Spy plan, Task 11; gate R8): the runner table, the chains, what the
//! exit status says of each part, the runners' own summary lines, and the book that joins runs to
//! worktrees and marks them stale. Every command and output here is made up.
use kaava_ipc::CheckState;
use kaava_supervisor::checks::{
    Exit, Found, Kind, Outcome, Run, book::{Book, STALE_GRACE_MS}, classify, outcome, summary,
};

fn kinds(command: &str) -> Vec<(Kind, String)> {
    classify(command).into_iter().map(|f| (f.kind, f.runner)).collect()
}

fn one(command: &str) -> Found {
    let f = classify(command);
    assert_eq!(f.len(), 1, "{command}: {f:?}");
    f.into_iter().next().unwrap()
}

/// Every runner of the table, as the bar names it.
#[test]
fn each_runner_is_named_with_its_kind() {
    use Kind::{Build as B, Tests as T};
    let table: &[(&str, Kind, &str)] = &[
        ("cargo test", T, "cargo test"),
        ("cargo test -p kaava-ipc --release", T, "cargo test"),
        ("cargo +nightly test", T, "cargo test"),
        ("cargo t", T, "cargo test"),
        ("cargo nextest run", T, "cargo nextest"),
        ("cargo build --release", B, "cargo build"),
        ("cargo check --workspace", B, "cargo check"),
        ("cargo clippy --workspace -- -D warnings", B, "cargo clippy"),
        ("C:\\tools\\cargo.exe test", T, "cargo test"),
        ("npm test", T, "npm test"),
        ("npm run test", T, "npm test"),
        ("npm run build", B, "npm run build"),
        ("npm run lint", B, "npm run lint"),
        ("npm --prefix web test", T, "npm test"),
        ("pnpm test", T, "pnpm test"),
        ("pnpm run test:e2e", T, "pnpm test:e2e"),
        ("pnpm -C apps/desktop build", B, "pnpm build"),
        ("pnpm --filter web lint", B, "pnpm lint"),
        ("pnpm typecheck", B, "pnpm typecheck"),
        ("yarn test", T, "yarn test"),
        ("yarn build", B, "yarn build"),
        ("bun test", T, "bun test"),
        ("node --test", T, "node --test"),
        ("node --import tsx --test test/a.test.ts", T, "node --test"),
        ("python -m unittest discover -s tests", T, "unittest"),
        ("deno test -A", T, "deno test"),
        ("pytest -q tests/", T, "pytest"),
        ("python -m pytest", T, "pytest"),
        ("go test ./...", T, "go test"),
        ("go build ./cmd/x", B, "go build"),
        ("dotnet test", T, "dotnet test"),
        ("dotnet build -c Release", B, "dotnet build"),
        ("make", B, "make"),
        ("make -j8 build", B, "make build"),
        ("make test", T, "make test"),
        ("vitest run", T, "vitest"),
        ("npx vitest run src/a.test.ts", T, "vitest"),
        ("pnpm exec vitest", T, "vitest"),
        ("jest --ci", T, "jest"),
        ("npx jest", T, "jest"),
        ("tsc --noEmit", B, "tsc"),
        ("npx tsc -p .", B, "tsc"),
        ("& cargo test", T, "cargo test"),
        ("RUST_LOG=debug cargo test", T, "cargo test"),
    ];
    for (cmd, kind, runner) in table {
        assert_eq!(kinds(cmd), [(*kind, (*runner).to_owned())], "{cmd}");
    }
}

/// The classifier reads commands, not words: a runner's name inside quotes, as an argument, or a
/// program the table doesn't hold is never a check.
#[test]
fn an_unknown_command_or_a_quoted_word_is_never_a_check() {
    for cmd in [
        "echo cargo test",
        "echo \"cargo test\"",
        "git commit -m \"fix tests\"",
        "git commit -m 'cargo build && pnpm test'",
        "grep -rn \"pnpm test\" docs",
        "bash -c \"cargo test\"",
        "cargo run --bin x",
        "cargo fmt",
        "cargo testx",
        "npm install",
        "pnpm install",
        "pnpm testing",
        "pnpm dev",
        "make clean",
        "go vet ./...",
        "dotnet run",
        "ls tests",
        "cat test.txt",
        "python build.py",
        "node test.js",
        "node app.js --test",
        "node --require --test app.js",
        "python -m unittester",
        "deno run test.ts",
        "sleep 600",
        "",
    ] {
        assert_eq!(kinds(cmd), [], "{cmd:?} is not a check");
    }
}

/// A chained line: each part is looked at; a build and a test run in one call are both seen.
#[test]
fn a_chained_powershell_line_holds_its_checks() {
    assert_eq!(kinds("cd apps\\desktop; pnpm test; if ($?) { pnpm typecheck }"), [(Kind::Build, "pnpm typecheck".into()), (Kind::Tests, "pnpm test".into())]);
    assert_eq!(kinds("$env:CARGO_TARGET_DIR = \"C:\\t\"; cargo test -p a; if ($?) { cargo test -p b }"), [(Kind::Tests, "cargo test".into())]);
    assert_eq!(kinds("cargo build && cargo test 2>&1 | tail -20"), [(Kind::Build, "cargo build".into()), (Kind::Tests, "cargo test".into())]);
    assert_eq!(kinds("cd web\n npm test"), [(Kind::Tests, "npm test".into())]);
    // Line continuations, POSIX and PowerShell (CRLF too): one command, its exit its own.
    for cmd in ["cargo test \\\n  --workspace", "cargo test `\r\n  --workspace"] {
        let f = one(cmd);
        assert!(f.exit_passes && f.exit_fails, "{cmd:?}: {f:?}");
    }
    assert_eq!(kinds("cargo fmt --check || cargo clippy"), [(Kind::Build, "cargo clippy".into())]);
}

/// What the whole command's exit says of each part: a success only through `&&` (or PowerShell's
/// `if ($?)`) to the end; a failure only for the last part, after nothing but setup.
#[test]
fn the_exit_is_a_parts_only_where_the_chain_makes_it_so() {
    let f = one("cd x && cargo test");
    assert!(f.exit_passes && f.exit_fails, "{f:?}");
    let f = one("cargo test");
    assert!(f.exit_passes && f.exit_fails);
    let f = one("cargo test; echo done");
    assert!(!f.exit_passes && !f.exit_fails, "a part before `;`: its exit is not the command's");
    let f = one("cargo test 2>&1");
    assert!(f.exit_passes && f.exit_fails, "a redirection is part of its word, not a separator");
    let f = one("cargo test 2>&1 | tail -5");
    assert!(!f.exit_passes && !f.exit_fails, "a pipe: the exit is the last program's");
    let f = one("cargo test || echo failed");
    assert!(!f.exit_passes && !f.exit_fails);
    let f = one("echo start; cargo test");
    assert!(f.exit_passes && f.exit_fails, "the last part after `;`: the exit is its own");
    let f = one("cat list.txt || cargo test");
    assert!(!f.exit_passes, "after `||`: a success may be the first program's");
    let checks = classify("cargo build && cargo test");
    let (build, tests) = (&checks[0], &checks[1]);
    assert!(build.exit_passes && !build.exit_fails, "{build:?}: a failure may be the build's or the tests'");
    assert!(tests.exit_passes && !tests.exit_fails, "{tests:?}: the build may have failed first");
    let f = one("pnpm lint; pnpm build");
    assert!(!f.exit_passes, "two builds in one call: a success says nothing of the lint before `;`");
    let f = one("pnpm test; if ($?) { pnpm test:e2e }");
    assert!(f.exit_passes, "if ($?) is `&&`");
}

fn out(state: CheckState, passed: Option<u32>, failed: Option<u32>, total: Option<u32>) -> Outcome {
    Outcome { state, passed, failed, total }
}

#[test]
fn the_outcome_comes_from_the_exit_then_the_summary_and_is_never_a_guessed_pass() {
    let plain = one("cargo test");
    assert_eq!(outcome(&plain, Exit::Success, "[made-up]"), out(CheckState::Passed, None, None, None));
    assert_eq!(outcome(&plain, Exit::Failure(Some(101)), "[made-up]"), out(CheckState::Failed, None, None, None));
    assert_eq!(outcome(&plain, Exit::Unknown, "[made-up]"), out(CheckState::Finished, None, None, None), "nothing said: finished, never passed");
    let piped = one("cargo test 2>&1 | tail -3");
    assert_eq!(outcome(&piped, Exit::Success, "[made-up]"), out(CheckState::Finished, None, None, None), "a pipe's success is not the tests'");
    assert_eq!(outcome(&piped, Exit::Success, "test result: FAILED. 2 passed; 1 failed; 0 ignored"), out(CheckState::Failed, Some(2), Some(1), None), "the summary says");
    assert_eq!(outcome(&piped, Exit::Success, "test result: ok. 4 passed; 0 failed; 0 ignored"), out(CheckState::Passed, Some(4), Some(0), None));
    // The exit says passed, a summary says something failed: failed (never a false pass).
    assert_eq!(outcome(&plain, Exit::Success, "test result: ok. 1 passed; 0 failed\ntest result: FAILED. 0 passed; 1 failed"), out(CheckState::Failed, Some(1), Some(1), None));
    // The exit says failed, every summary line says ok (a crate that didn't compile): failed.
    assert_eq!(outcome(&plain, Exit::Failure(None), "test result: ok. 3 passed; 0 failed"), out(CheckState::Failed, Some(3), Some(0), None));
    // A test run that didn't compile, piped: its build line says so.
    assert_eq!(outcome(&piped, Exit::Success, "error: could not compile `x` (lib test) due to 2 previous errors"), out(CheckState::Failed, None, None, None));
    // A build: no counts, ever.
    let b = one("cargo build | tail -1");
    assert_eq!(outcome(&b, Exit::Success, "test result: ok. 3 passed; 0 failed"), out(CheckState::Finished, None, None, None));
    assert_eq!(outcome(&b, Exit::Success, "error: could not compile `x`"), out(CheckState::Failed, None, None, None));
}

/// Each runner's summary, as its docs print it (made-up numbers). Counts are the runner's own,
/// summed over its lines; a line count is never one.
#[test]
fn each_runners_summary_gives_its_counts() {
    let t = |text: &str| {
        let s = summary::tests(text);
        (s.passed, s.failed, s.total, s.ok)
    };
    // cargo: one line per test binary, summed.
    assert_eq!(t("running 3 tests\ntest a ... ok\ntest b ... ok\ntest c ... ok\n\ntest result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\ntest result: ok. 9 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n"), (Some(12), Some(0), None, Some(true)));
    assert_eq!(t("test result: FAILED. 7 passed; 2 failed; 0 ignored"), (Some(7), Some(2), None, Some(false)));
    // nextest.
    assert_eq!(t("     Summary [   1.204s] 14 tests run: 13 passed, 1 failed, 2 skipped"), (Some(13), Some(1), Some(14), Some(false)));
    assert_eq!(t("     Summary [   0.400s] 5 tests run: 5 passed, 0 skipped"), (Some(5), Some(0), Some(5), Some(true)));
    // vitest.
    assert_eq!(t(" Test Files  2 passed (2)\n      Tests  877 passed (877)\n   Start at  14:02:11"), (Some(877), Some(0), Some(877), Some(true)));
    assert_eq!(t(" Test Files  1 failed | 1 passed (2)\n      Tests  2 failed | 40 passed | 1 skipped (43)"), (Some(40), Some(2), Some(43), Some(false)));
    // jest.
    assert_eq!(t("Test Suites: 1 failed, 3 passed, 4 total\nTests:       3 failed, 21 passed, 24 total\nSnapshots:   0 total"), (Some(21), Some(3), Some(24), Some(false)));
    assert_eq!(t("Tests:       5 passed, 5 total"), (Some(5), Some(0), Some(5), Some(true)));
    // pytest.
    assert_eq!(t("========== 2 failed, 10 passed, 1 skipped in 0.42s =========="), (Some(10), Some(2), None, Some(false)));
    assert_eq!(t("10 passed in 0.12s"), (Some(10), Some(0), None, Some(true)));
    assert_eq!(t("==== 1 passed, 1 error in 0.30s ===="), (Some(1), Some(1), None, Some(false)), "an error is not a pass");
    // dotnet, both forms.
    assert_eq!(t("Passed!  - Failed:     0, Passed:    12, Skipped:     0, Total:    12, Duration: 1 s - a.dll (net8.0)\nFailed!  - Failed:     1, Passed:     3, Skipped:     0, Total:     4, Duration: 2 s - b.dll (net8.0)"), (Some(15), Some(1), Some(16), Some(false)));
    assert_eq!(t("Test summary: total: 8, failed: 0, succeeded: 8, skipped: 0, duration: 1.1s"), (Some(8), Some(0), Some(8), Some(true)));
    // go test: per package, no test counts.
    assert_eq!(t("ok  \texample.com/a\t0.012s\nok  \texample.com/b\t(cached)"), (None, None, None, Some(true)));
    assert_eq!(t("--- FAIL: TestX (0.00s)\nFAIL\nFAIL\texample.com/a\t0.010s"), (None, None, None, Some(false)));
    // Node's own runner (22.16), whole or through `tail`, in both its forms.
    let node = |mark: &str, pass: u32, fail: u32, cancelled: u32| format!("  ...\n1..3\n{mark} tests 3\n{mark} suites 0\n{mark} pass {pass}\n{mark} fail {fail}\n{mark} cancelled {cancelled}\n{mark} skipped 0\n{mark} todo 0\n{mark} duration_ms 49.1\n");
    for mark in ["#", "\u{2139}"] {
        assert_eq!(outcome(&one("node --test 2>&1 | tail -10"), Exit::Success, &node(mark, 3, 0, 0)), out(CheckState::Passed, Some(3), Some(0), Some(3)));
        assert_eq!(outcome(&one("node --test 2>&1 | tail -10"), Exit::Success, &node(mark, 1, 2, 0)), out(CheckState::Failed, Some(1), Some(2), Some(3)));
        assert_eq!(outcome(&one("node --test 2>&1 | tail -10"), Exit::Success, &node(mark, 2, 0, 1)), out(CheckState::Failed, Some(2), Some(1), Some(3)), "cancelled is not passed");
    }
    assert_eq!(outcome(&one("node --test 2>&1 | tail -5"), Exit::Success, "# cancelled 0\n# skipped 0\n# todo 0\n# duration_ms 49.1\n").state, CheckState::Finished, "its counts cut off: not known");
    // Python's own.
    assert_eq!(outcome(&one("python -m unittest 2>&1 | tail -3"), Exit::Success, "Ran 2 tests in 0.001s\n\nOK\n"), out(CheckState::Passed, Some(2), Some(0), Some(2)));
    assert_eq!(outcome(&one("python -m unittest 2>&1 | tail -3"), Exit::Success, "Ran 4 tests in 0.001s\n\nFAILED (failures=1, errors=2, skipped=1)\n"), out(CheckState::Failed, Some(0), Some(3), Some(4)));
    assert_eq!(outcome(&one("python -m unittest 2>&1 | tail -3"), Exit::Success, "OK\n").state, CheckState::Finished, "an OK of something else");
    // Deno.
    assert_eq!(outcome(&one("deno test | tail -3"), Exit::Success, "ok | 3 passed | 0 failed (12ms)\n"), out(CheckState::Passed, Some(3), Some(0), None));
    assert_eq!(outcome(&one("deno test | tail -3"), Exit::Success, "FAILED | 1 passed | 2 failed (12ms)\n"), out(CheckState::Failed, Some(1), Some(2), None));
    // bun.
    assert_eq!(t(" 12 pass\n 1 fail\nRan 13 tests across 2 files. [40.00ms]"), (Some(12), Some(1), Some(13), Some(false)));
    // Boundaries: no summary, no counts; lines that only look like results are not counted.
    assert_eq!(t("test a ... ok\ntest b ... ok\nall good, 3 passed by hand"), (None, None, None, None));
    assert_eq!(t(""), (None, None, None, None));
    // ANSI colour around the numbers.
    assert_eq!(t("      Tests  \u{1b}[32m3 passed\u{1b}[39m (3)"), (Some(3), Some(0), Some(3), Some(true)));
}

#[test]
fn a_builds_own_lines_say_failed_or_succeeded() {
    assert_eq!(summary::build("error: could not compile `kaava` (bin \"x\") due to 1 previous error"), Some(false));
    assert_eq!(summary::build("src/a.ts(3,1): error TS2304: Cannot find name 'x'.\nFound 1 error in src/a.ts:3"), Some(false));
    assert_eq!(summary::build("Build FAILED.\n    0 Warning(s)\n    1 Error(s)"), Some(false));
    assert_eq!(summary::build("Build succeeded.\n    0 Warning(s)\n    0 Error(s)"), Some(true));
    assert_eq!(summary::build("    Finished `dev` profile [unoptimized + debuginfo] target(s) in 2.31s"), None, "cargo's Finished is printed by a test run too: not a build's verdict");
    assert_eq!(summary::build("[made-up output]"), None);
}

// ---- The book ----

fn repo(dir: &std::path::Path) -> std::path::PathBuf {
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join(".git").join("HEAD"), "ref: refs/heads/main\n").unwrap();
    dir.to_path_buf()
}

fn run(call: &str, kind: Kind, runner: &str, cwd: &std::path::Path, started: u64, ended: Option<u64>, state: CheckState) -> Run {
    Run {
        call: call.into(),
        kind,
        runner: runner.into(),
        command: runner.into(),
        cwd: Some(cwd.to_string_lossy().into_owned()),
        started: Some(started),
        ended,
        outcome: Outcome { state, passed: None, failed: None, total: None },
    }
}

fn key(p: &std::path::Path) -> String {
    p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// A run joins the worktree its folder is in; its start shows as running, its end replaces it;
/// two tabs in one worktree: the latest run wins.
#[test]
fn the_latest_run_in_a_worktree_wins_whichever_tab_made_it() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(&d.path().join("r"));
    std::fs::create_dir_all(root.join("apps").join("web")).unwrap();
    let book = Book::new();
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let t = std::sync::Arc::clone(&told);
    book.on_change(std::sync::Arc::new(move |p: &std::path::Path| t.lock().unwrap().push(p.to_path_buf())));
    book.record(1, &[run("a", Kind::Tests, "cargo test", &root, 1_000, None, CheckState::Running)]);
    let c = book.checks(&root);
    assert_eq!(c.tests.as_ref().map(|t| (t.state, t.session_id, t.at)), Some((CheckState::Running, 1, 1_000)));
    assert!(c.build.is_none());
    assert_eq!(told.lock().unwrap().len(), 1, "the root told once");
    book.record(1, &[run("a", Kind::Tests, "cargo test", &root, 1_000, Some(5_000), CheckState::Passed)]);
    let c = book.checks(&root);
    assert_eq!(c.tests.as_ref().map(|t| (t.state, t.at)), Some((CheckState::Passed, 5_000)), "its end replaces its start");
    // Tab 2 starts a run later in a subfolder of the same worktree: it is the latest.
    book.record(2, &[run("b", Kind::Tests, "pnpm test", &root.join("apps").join("web"), 6_000, Some(9_000), CheckState::Failed)]);
    let c = book.checks(&root);
    assert_eq!(c.tests.as_ref().map(|t| (t.session_id, t.runner.as_str(), t.state)), Some((2, "pnpm test", CheckState::Failed)));
    // Tab 1's run that started before tab 2's but ended after it is not the latest.
    book.record(1, &[run("c", Kind::Tests, "cargo test", &root, 5_500, Some(12_000), CheckState::Passed)]);
    assert_eq!(book.checks(&root).tests.map(|t| t.session_id), Some(2), "the latest started wins");
    // The review's list: each session's latest per runner.
    let mut l: Vec<(u32, String, CheckState)> = book.latest(&root).into_iter().map(|c| (c.session_id, c.runner, c.state)).collect();
    l.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    assert_eq!(l, [(1, "cargo test".into(), CheckState::Passed), (2, "pnpm test".into(), CheckState::Failed)]);
    assert_eq!(book.latest(&root).iter().find(|c| c.session_id == 1).map(|c| c.at), Some(12_000), "session 1's latest cargo test");
}

/// Stale: a change notice later than the run's end plus the grace; not one within it, never a
/// running check's.
#[test]
fn a_change_after_the_run_makes_it_stale() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(&d.path().join("r"));
    let book = Book::new();
    book.record(1, &[run("a", Kind::Tests, "cargo test", &root, 1_000, Some(5_000), CheckState::Passed), run("a", Kind::Build, "cargo build", &root, 1_000, Some(5_000), CheckState::Passed)]);
    book.record(1, &[run("b", Kind::Build, "cargo build", &root, 6_000, None, CheckState::Running)]);
    book.changed(&key(&root), 5_000 + STALE_GRACE_MS - 1);
    assert!(!book.checks(&root).tests.unwrap().stale, "within the grace: the run's own last writes");
    book.changed(&key(&root), 5_000 + STALE_GRACE_MS);
    let c = book.checks(&root);
    assert!(c.tests.unwrap().stale, "a change after the run");
    assert!(!c.build.unwrap().stale, "a running check is never stale");
    // Not even after a change long after its start.
    book.changed(&key(&root), 6_000 + 10 * STALE_GRACE_MS);
    assert!(!book.checks(&root).build.unwrap().stale, "a running check is never stale");
    assert!(book.latest(&root).iter().any(|c| c.stale), "the review's list says it too");
    // An older notice told late never takes the newer one back.
    book.changed(&key(&root), 10);
    assert!(book.checks(&root).tests.unwrap().stale);
}

/// A run outside any repository is dropped; one in a worktree nested in a main checkout
/// (`.claude\worktrees\x`) is that worktree's, never the main checkout's.
#[test]
fn a_run_joins_its_own_worktree_only() {
    let d = tempfile::tempdir().unwrap();
    let main = repo(&d.path().join("m"));
    let nested = main.join(".claude").join("worktrees").join("x");
    std::fs::create_dir_all(&nested).unwrap();
    std::fs::create_dir_all(main.join(".git").join("worktrees").join("x")).unwrap();
    std::fs::write(nested.join(".git"), format!("gitdir: {}\n", main.join(".git").join("worktrees").join("x").display())).unwrap();
    let outside = d.path().join("plain");
    std::fs::create_dir_all(&outside).unwrap();
    let book = Book::new();
    book.record(1, &[run("a", Kind::Tests, "cargo test", &nested, 1_000, Some(2_000), CheckState::Passed)]);
    book.record(1, &[run("b", Kind::Build, "cargo build", &outside, 1_000, Some(2_000), CheckState::Passed)]);
    assert!(book.checks(&main).is_empty(), "the nested worktree's run is not the main checkout's");
    assert_eq!(book.checks(&nested).tests.map(|t| t.runner), Some("cargo test".into()));
    assert!(book.checks(&outside).is_empty());
    assert!(book.latest(&outside).is_empty());
}

/// A session's end: what it still ran is finished (how, unknown), never passed.
#[test]
fn a_run_still_going_when_its_session_ends_is_finished() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(&d.path().join("r"));
    let book = Book::new();
    book.record(1, &[run("a", Kind::Tests, "cargo test", &root, 1_000, None, CheckState::Running)]);
    book.record(2, &[run("b", Kind::Build, "cargo build", &root, 1_500, None, CheckState::Running)]);
    book.ended(1, 3_000);
    let c = book.checks(&root);
    assert_eq!(c.tests.map(|t| (t.state, t.at)), Some((CheckState::Finished, 3_000)));
    assert_eq!(c.build.map(|t| t.state), Some(CheckState::Running), "another session's run goes on");
}

/// At most [`kaava_supervisor::checks::book::RUNS_MAX`] runs are kept per worktree.
#[test]
fn a_worktrees_runs_are_capped() {
    use kaava_supervisor::checks::book::RUNS_MAX;
    let d = tempfile::tempdir().unwrap();
    let root = repo(&d.path().join("r"));
    let book = Book::new();
    for i in 0..(RUNS_MAX as u64 + 10) {
        book.record(1, &[run(&format!("c{i}"), Kind::Tests, &format!("r{i}"), &root, i, Some(i), CheckState::Passed)]);
    }
    let l = book.latest(&root);
    assert_eq!(l.len(), RUNS_MAX);
    assert!(!l.iter().any(|c| c.runner == "r0"), "the oldest dropped");
    assert_eq!(book.checks(&root).tests.map(|t| t.runner), Some(format!("r{}", RUNS_MAX + 9)));
}

// ---- From a Claude transcript (synthetic fixtures) ----

mod claude {
    use std::path::{Path, PathBuf};

    use kaava_ipc::CheckState;
    use kaava_supervisor::{
        agents::claude::{clock, folder, spy_watch::Reader, tail},
        checks::{Kind, Run},
    };

    const S: &str = "7c2e9a14-3b6d-4f80-a5c1-9d0e2f4b6a38";
    const OK: &str = "5a1d3c2e-0b7f-4c3a-9e21-6f4d8b2a1c90";

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude-sessions").join(name)).unwrap()
    }

    type Row = (String, Kind, String, CheckState, Option<u32>, Option<u32>);

    /// Each run's last word: (its call's last two characters, kind, runner, state, passed, failed).
    fn last(runs: &[Run]) -> Vec<Row> {
        let mut out: Vec<Row> = Vec::new();
        for r in runs {
            let row = (r.call[r.call.len() - 2..].to_owned(), r.kind, r.runner.clone(), r.outcome.state, r.outcome.passed, r.outcome.failed);
            match out.iter_mut().find(|o| o.0 == row.0 && o.1 == row.1) {
                Some(o) => *o = row,
                None => out.push(row),
            }
        }
        out
    }

    /// The fixture's calls: a chained PowerShell line (a test run with its vitest summary, and a
    /// typecheck), `echo cargo test` (none), a piped test run whose summary says failed, a
    /// background build ended `failed` by its notification, an interrupted test run (finished), one
    /// still running, an error result with no exit line (finished, never passed), and a build whose
    /// command goes on past its first line.
    #[test]
    fn a_transcripts_runs_and_their_ends() {
        use CheckState::*;
        let runs = tail::runs(&fixture("bash-checks.jsonl"), S, None);
        assert_eq!(
            last(&runs),
            [
                ("01".into(), Kind::Build, "pnpm typecheck".into(), Passed, None, None),
                ("01".into(), Kind::Tests, "pnpm test".into(), Passed, Some(12), Some(0)),
                ("03".into(), Kind::Tests, "cargo test".into(), Failed, Some(4), Some(1)),
                ("04".into(), Kind::Build, "pnpm build".into(), Failed, None, None),
                ("05".into(), Kind::Tests, "cargo test".into(), Finished, None, None),
                ("06".into(), Kind::Tests, "go test".into(), Running, None, None),
                ("07".into(), Kind::Tests, "pnpm test".into(), Finished, None, None),
                ("08".into(), Kind::Build, "cargo build".into(), Passed, None, None),
            ]
        );
        // A command is kept as its first line (the Spy plan's D4), never more.
        assert_eq!(runs.iter().find(|r| r.call.ends_with("08")).unwrap().command, "cargo build --release \\");
        // Each run is seen running first, at its call's time, then ended at its result's.
        assert_eq!(runs.iter().find(|r| r.call.ends_with("03")).unwrap().outcome.state, Running);
        let end = runs.iter().rev().find(|r| r.call.ends_with("03")).unwrap();
        assert_eq!((end.started, end.ended), (clock::parse("2026-11-26T10:02:00.000Z"), clock::parse("2026-11-26T10:02:40.000Z")));
        // The background build: still running after its launch's result, ended by the notification.
        let bg: Vec<CheckState> = runs.iter().filter(|r| r.call.ends_with("04")).map(|r| r.outcome.state).collect();
        assert_eq!(bg, [Running, Failed]);
        assert_eq!(runs.iter().find(|r| r.call.ends_with("01")).unwrap().command, "cd apps\\desktop; pnpm test; if ($?) { pnpm typecheck }");
        assert!(runs.iter().all(|r| r.cwd.as_deref() == Some("C:\\Users\\USER\\scratch\\s")));
        // Privacy: nothing of the output is kept.
        assert!(!format!("{runs:?}").contains("MADEUP-OUTPUT-MARKER"), "the output's text was kept");
        assert!(!format!("{runs:?}").contains("MADEUP-SECOND-LINE"), "a command's second line was kept");
    }

    /// The Task 1 fixtures: a passing `cargo test` with its summary; a failing PowerShell one
    /// (`Exit code 101`); a time-out of `sleep` (not a check).
    #[test]
    fn the_task_1_fixtures_pass_and_fail() {
        let ok = last(&tail::runs(&fixture("bash-result-ok.jsonl"), OK, None));
        assert_eq!(ok[0], ("01".into(), Kind::Tests, "cargo test".into(), CheckState::Passed, Some(3), Some(0)));
        assert_eq!(ok[1], ("02".into(), Kind::Tests, "pnpm test".into(), CheckState::Passed, None, None), "spilled, no file to read: the exit only, no counts");
        let failed = last(&tail::runs(&fixture("bash-result-failed.jsonl"), OK, None));
        assert_eq!(failed, [("01".into(), Kind::Tests, "cargo test".into(), CheckState::Failed, Some(2), Some(1))]);
    }

    fn write(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// Through the Spy's reader: a spilled output's summary read from the conversation's own
    /// `tool-results` file (its tail only), a subagent's run with the tab's folder (its record has
    /// none), and Claude's folder untouched.
    #[test]
    fn the_spys_reader_hands_on_runs_with_a_spilled_summary() {
        let d = tempfile::tempdir().unwrap();
        let claude = d.path().join("claude");
        let cwd = "C:\\Users\\USER\\scratch\\s";
        let project = claude.join("projects").join(folder::encode(cwd));
        write(&project.join(format!("{OK}.jsonl")), &fixture("bash-result-ok.jsonl"));
        // The spilled output: 75 KB of made-up lines, its summary at the end.
        let mut spilled = "[made-up line]\n".repeat(5000).into_bytes();
        spilled.extend_from_slice(b"      Tests  877 passed (877)\n");
        write(&project.join(OK).join("tool-results").join("toolu_01MADEUPBASHOK00000000002.txt"), &spilled);
        let sub = format!(
            "{{\"type\":\"assistant\",\"isSidechain\":true,\"sessionId\":\"{OK}\",\"timestamp\":\"2026-11-26T01:05:00.000Z\",\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"id\":\"toolu_SUB1\",\"name\":\"Bash\",\"input\":{{\"command\":\"cargo clippy -- -D warnings\"}}}}]}}}}\n\
             {{\"type\":\"user\",\"isSidechain\":true,\"sessionId\":\"{OK}\",\"timestamp\":\"2026-11-26T01:05:30.000Z\",\"message\":{{\"content\":[{{\"type\":\"tool_result\",\"tool_use_id\":\"toolu_SUB1\",\"content\":\"Exit code 101\\n[made-up]\",\"is_error\":true}}]}}}}\n"
        );
        write(&project.join(OK).join("subagents").join("agent-a0b1c2d3e4f5a6b7c.jsonl"), sub.as_bytes());
        write(&project.join(OK).join("subagents").join("agent-a0b1c2d3e4f5a6b7c.meta.json"), br#"{"agentType":"general-purpose","description":"[made-up]","spawnDepth":1}"#);
        let before = tree(&claude);
        let mut r = Reader::new(&claude, OK, Some(cwd.to_owned()), None);
        r.refresh();
        let runs = r.take_runs();
        let rows = last(&runs);
        assert!(rows.contains(&("02".into(), Kind::Tests, "pnpm test".into(), CheckState::Passed, Some(877), Some(0))), "{rows:?}");
        let clippy = runs.iter().rev().find(|x| x.call == "toolu_SUB1").expect("the subagent's run");
        assert_eq!((clippy.kind, clippy.outcome.state, clippy.cwd.as_deref()), (Kind::Build, CheckState::Failed, Some(cwd)));
        assert!(r.take_runs().is_empty(), "taken once");
        r.refresh();
        assert!(r.take_runs().is_empty(), "nothing new: nothing again");
        assert_eq!(tree(&claude), before, "Claude's folder untouched");
    }

    /// Every file under `dir` with its size and write time.
    fn tree(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
        let mut out = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let m = e.metadata().unwrap();
                if m.is_dir() {
                    stack.push(e.path());
                } else {
                    out.push((e.path(), m.len(), m.modified().unwrap()));
                }
            }
        }
        out.sort();
        out
    }
}
