//! Build and test facts from runs a tab made (the Spy plan, Task 11), agent-neutral: which part of
//! a shell command is a build or a test run ([`classify`]), and its outcome from what the command's
//! result says ([`outcome`]). Kaava never runs a build or a test itself.
//!
//! - **Only known runners** ([`classify`]): the command is split on `&&`, `||`, `;`, `|`, new
//!   lines and PowerShell's `if ($?) { … }`; a part whose program and subcommand are in the table
//!   is a check. Words inside quotes are arguments, never a runner (`echo "cargo test"`,
//!   `git commit -m "fix tests"`). Anything else is not a check.
//! - **The outcome** ([`outcome`]): from the exit status where the whole command's status is the
//!   part's own, else from the runner's own summary line ([`summary`]), else "finished": never
//!   "passed" without one of them saying so.
//! - **Counts and states only.** The output is read in memory for its summary lines and dropped:
//!   nothing of it is kept, sent or stored.

pub mod book;
pub mod summary;

pub use kaava_ipc::CheckState;

/// Which of the status bar's two slots a run fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Build,
    Tests,
}

/// A check found in a command: its kind, its runner as the bar names it (`cargo test`, `vitest`,
/// `pnpm lint`), and what the command's exit status says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub runner: String,
    /// A success of the whole command means this part succeeded (only `&&` after it).
    pub exit_passes: bool,
    /// A failure of the whole command is this part's (it is the last, after nothing but setup).
    pub exit_fails: bool,
}

/// The whole command's exit, as its result says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Success,
    /// A non-zero exit, with its code when the result names it.
    Failure(Option<i32>),
    /// Nothing says (interrupted, timed out, an error that is no exit).
    Unknown,
}

/// A check's outcome: its state and the counts its runner printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub state: CheckState,
    pub passed: Option<u32>,
    pub failed: Option<u32>,
    pub total: Option<u32>,
}

/// The most of a command the classifier reads.
const COMMAND_MAX: usize = 8 << 10;

/// The checks in `command`: at most one per kind, the build first (see the module docs). Two parts
/// of one kind are one check, named by the last: the exit passes it only if it passes both.
pub fn classify(command: &str) -> Vec<Found> {
    if command.len() > COMMAND_MAX {
        return Vec::new();
    }
    let (parts, conns) = parts(&tokens(command));
    let n = parts.len();
    let mut out: Vec<Found> = Vec::new();
    for (k, words) in parts.iter().enumerate() {
        let Some((kind, runner)) = runner(words, 0) else { continue };
        let exit_passes = !matches!(conns[k], Conn::Or | Conn::Other) && conns[k + 1..n].iter().all(|c| *c == Conn::And);
        let exit_fails = k + 1 == n && ran_after_setup(&parts, &conns, k);
        match out.iter_mut().find(|f| f.kind == kind) {
            Some(f) => *f = Found { kind, runner, exit_passes: f.exit_passes && exit_passes, exit_fails },
            None => out.push(Found { kind, runner, exit_passes, exit_fails }),
        }
    }
    out.sort_by_key(|f| f.kind == Kind::Tests);
    out
}

/// `found`'s outcome, from the whole command's `exit` and the tail of its `output`: failed if
/// either says so, passed if one says so and neither says failed, else finished.
pub fn outcome(found: &Found, exit: Exit, output: &str) -> Outcome {
    let from_exit = match exit {
        Exit::Success if found.exit_passes => Some(true),
        Exit::Failure(_) if found.exit_fails => Some(false),
        _ => None,
    };
    let (said, counts) = match found.kind {
        Kind::Tests => {
            let s = summary::tests(output);
            // A test run that didn't compile says so in its build's lines.
            let said = if summary::build(output) == Some(false) { Some(false) } else { s.ok };
            (said, (s.passed, s.failed, s.total))
        }
        Kind::Build => (summary::build(output), (None, None, None)),
    };
    let state = if from_exit == Some(false) || said == Some(false) {
        CheckState::Failed
    } else if from_exit == Some(true) || said == Some(true) {
        CheckState::Passed
    } else {
        CheckState::Finished
    };
    Outcome { state, passed: counts.0, failed: counts.1, total: counts.2 }
}

/// The last test run in a conversation's `items`, as session `session_id`'s: how it went by its end and by
/// what it printed (`output`, asked for by the call's id). `stale`: files were edited after it.
pub fn last_tests(items: &[kaava_ipc::TalkItem], session_id: kaava_ipc::SessionId, output: impl Fn(&str) -> Option<String>) -> Option<kaava_ipc::Check> {
    use kaava_ipc::{TalkItem as I, TalkState};
    let (at, id, command, found, when) = items.iter().enumerate().rev().find_map(|(i, t)| match t {
        I::Did { id, tool, what: Some(cmd), at, .. } if RUNS.contains(&tool.as_str()) => classify(cmd).into_iter().find(|f| f.kind == Kind::Tests).map(|f| (i, id, cmd, f, *at)),
        _ => None,
    })?;
    let ended = items[at..].iter().find_map(|t| match t {
        I::Ended { id: e, state } if e == id => Some(*state),
        _ => None,
    });
    let outcome = match ended {
        None => Outcome { state: CheckState::Running, passed: None, failed: None, total: None },
        Some(state) => {
            let exit = match state {
                TalkState::Failed => Exit::Failure(None),
                // Codex's older records say that a call ended, never how.
                _ if id.starts_with("call_") => Exit::Unknown,
                _ => Exit::Success,
            };
            outcome(&found, exit, &output(id).unwrap_or_default())
        }
    };
    let stale = items[at..].iter().any(|t| matches!(t, I::Did { tool, .. } if EDITS.contains(&tool.as_str())));
    let line = command.lines().next().unwrap_or_default().trim();
    Some(kaava_ipc::Check {
        state: outcome.state,
        runner: found.runner,
        command: line.chars().take(80).collect(),
        passed: outcome.passed,
        failed: outcome.failed,
        total: outcome.total,
        session_id,
        at: when.unwrap_or(0),
        stale,
    })
}

/// The tools that run a command, and those that edit a file, in either agent's records.
const RUNS: [&str; 3] = ["Bash", "PowerShell", "exec_command"];
const EDITS: [&str; 5] = ["Edit", "Write", "MultiEdit", "NotebookEdit", "apply_patch"];

// ---- The command's parts ----

#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    text: String,
    /// Some of it was in quotes: an argument, never a runner's name.
    quoted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    And,
    Or,
    Pipe,
    Seq,
    Open,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(Word),
    Sep(Sep),
}

/// How a part follows the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Conn {
    /// Runs whatever came before, or it is the first.
    Seq,
    /// Only if what came before succeeded (`&&`, PowerShell's `if ($?) {`).
    And,
    /// The next program in a pipe.
    Pipe,
    /// Only if what came before failed (`||`).
    Or,
    /// Anything else (inside another block): nothing is known.
    Other,
}

/// `command`'s words and separators: quotes keep their separators as text, `2>&1` is a word.
fn tokens(command: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut chars = command.chars().peekable();
    let flush = |out: &mut Vec<Tok>, word: &mut String, quoted: &mut bool| {
        if !word.is_empty() || *quoted {
            out.push(Tok::Word(Word { text: std::mem::take(word), quoted: *quoted }));
        }
        *quoted = false;
    };
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {
                quoted = true;
                while let Some(q) = chars.next() {
                    if q == c {
                        break;
                    }
                    if c == '"' && q == '\\' && chars.peek() == Some(&'"') {
                        word.push(chars.next().unwrap_or('"'));
                        continue;
                    }
                    word.push(q);
                }
            }
            // PowerShell's escape; before a line end, a continuation.
            '`' => match chars.next() {
                Some(e @ ('\n' | '\r')) => {
                    if e == '\r' && chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    flush(&mut out, &mut word, &mut quoted);
                }
                Some(e) => word.push(e),
                None => {}
            },
            '#' if word.is_empty() && !quoted => {
                while chars.peek().is_some_and(|&n| n != '\n') {
                    chars.next();
                }
            }
            '\n' | '\r' | ';' => {
                flush(&mut out, &mut word, &mut quoted);
                out.push(Tok::Sep(Sep::Seq));
            }
            '&' if chars.peek() == Some(&'&') => {
                chars.next();
                flush(&mut out, &mut word, &mut quoted);
                out.push(Tok::Sep(Sep::And));
            }
            // A redirection (`2>&1`, `&>file`): part of the word.
            '&' if word.ends_with(['>', '<']) || chars.peek() == Some(&'>') => word.push(c),
            '&' => {
                flush(&mut out, &mut word, &mut quoted);
                // PowerShell's call operator at a part's start; else a background job's end.
                let at_start = matches!(out.last(), None | Some(Tok::Sep(_)));
                if !at_start {
                    out.push(Tok::Sep(Sep::Seq));
                }
            }
            '|' => {
                flush(&mut out, &mut word, &mut quoted);
                if chars.peek() == Some(&'|') {
                    chars.next();
                    out.push(Tok::Sep(Sep::Or));
                } else {
                    out.push(Tok::Sep(Sep::Pipe));
                }
            }
            '{' | '}' => {
                flush(&mut out, &mut word, &mut quoted);
                out.push(Tok::Sep(if c == '{' { Sep::Open } else { Sep::Close }));
            }
            // A POSIX line continuation: one command goes on.
            '\\' if matches!(chars.peek(), Some('\n' | '\r')) => {
                if chars.next() == Some('\r') && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                flush(&mut out, &mut word, &mut quoted);
            }
            c if c.is_whitespace() || c == '(' || c == ')' => flush(&mut out, &mut word, &mut quoted),
            c => word.push(c),
        }
    }
    flush(&mut out, &mut word, &mut quoted);
    out
}

/// The parts (each a list of words) and how each follows the one before (`conns[k]` for part `k`,
/// and one past the end for none).
fn parts(toks: &[Tok]) -> (Vec<Vec<Word>>, Vec<Conn>) {
    let (mut parts, mut conns) = (Vec::new(), Vec::new());
    let mut cur: Vec<Word> = Vec::new();
    let mut pending = Conn::Seq;
    for t in toks {
        match t {
            Tok::Word(w) => cur.push(w.clone()),
            Tok::Sep(Sep::Open) => {
                // A block's head: PowerShell's "if the last one succeeded" is `&&`; any other
                // head (`if (…)`, `foreach`, `try`) leaves nothing known.
                let head: Vec<String> = cur.iter().map(|w| w.text.to_lowercase()).collect();
                let succeeded = matches!(head.iter().map(String::as_str).collect::<Vec<_>>().as_slice(), ["if", "$?"] | ["if", "$lastexitcode", "-eq", "0"]);
                pending = if succeeded && pending <= Conn::And { Conn::And } else { Conn::Other };
                cur.clear();
            }
            Tok::Sep(s) => {
                let conn = match s {
                    Sep::And => Conn::And,
                    Sep::Or => Conn::Or,
                    Sep::Pipe => Conn::Pipe,
                    Sep::Seq | Sep::Close | Sep::Open => Conn::Seq,
                };
                if cur.is_empty() {
                    pending = pending.max(conn);
                } else {
                    parts.push(std::mem::take(&mut cur));
                    conns.push(pending);
                    pending = conn;
                }
            }
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
        conns.push(pending);
    }
    conns.push(Conn::Seq); // after the last: nothing
    (parts, conns)
}

/// Part `k` ran for sure, or only after setup parts (`cd`, an environment variable) chained with
/// `&&`: a failure of the whole command is then its own.
fn ran_after_setup(parts: &[Vec<Word>], conns: &[Conn], k: usize) -> bool {
    let mut k = k;
    loop {
        match conns[k] {
            Conn::Seq => return true,
            Conn::And if k > 0 && is_setup(&parts[k - 1]) => k -= 1,
            _ => return false,
        }
    }
}

fn is_setup(words: &[Word]) -> bool {
    let Some(first) = words.first() else { return true };
    let p = first.text.to_lowercase();
    if p.starts_with("$env:") || is_assignment(first) {
        return true;
    }
    matches!(program(&p).as_str(), "cd" | "chdir" | "pushd" | "set-location" | "sl" | "export" | "set" | "source" | ".")
}

/// `NAME=value` (a POSIX shell's environment prefix).
fn is_assignment(w: &Word) -> bool {
    let Some((name, _)) = w.text.split_once('=') else { return false };
    !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A program word's name: its file name, without `.exe`, `.cmd`, `.bat` or `.ps1`, lower case.
fn program(text: &str) -> String {
    let name = text.rsplit(['\\', '/']).next().unwrap_or(text).to_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".ps1"] {
        if let Some(stem) = name.strip_suffix(ext) {
            return stem.to_owned();
        }
    }
    name
}

/// The words after `words[0]` that a tool's own options take a value for, skipped with them.
fn skip_options<'a>(words: &'a [Word], with_value: &[&str]) -> &'a [Word] {
    let mut i = 0;
    while let Some(w) = words.get(i) {
        let t = w.text.as_str();
        if w.quoted || !(t.starts_with('-') || t.starts_with('+')) {
            break;
        }
        i += if with_value.contains(&t) { 2 } else { 1 };
    }
    words.get(i..).unwrap_or(&[])
}

/// The first word, if it is a bare (unquoted) word.
fn bare(words: &[Word]) -> Option<&str> {
    words.first().filter(|w| !w.quoted).map(|w| w.text.as_str())
}

/// A package manager's script name as a check: `test`, `test:*`, `build`, `build:*`, `lint`,
/// `lint:*`, `typecheck`, `type-check`.
fn script_kind(s: &str) -> Option<Kind> {
    let base = s.split(':').next().unwrap_or(s);
    match base {
        "test" => Some(Kind::Tests),
        "build" | "lint" => Some(Kind::Build),
        "typecheck" | "type-check" if base == s => Some(Kind::Build),
        _ => None,
    }
}

/// The runner a part is, from its program and subcommand (see the module docs). `depth`: wrappers
/// (`npx`, `pnpm exec`, `uv run`…) seen so far.
fn runner(words: &[Word], depth: u8) -> Option<(Kind, String)> {
    if depth > 3 {
        return None;
    }
    // A POSIX environment prefix and `env`/`time` wrappers.
    let start = words.iter().position(|w| !is_assignment(w) || w.quoted)?;
    let words = &words[start..];
    let first = words.first()?;
    let prog = program(&first.text);
    let rest = &words[1..];
    let wrapped = |r: &[Word]| runner(r, depth + 1);
    let t = |s: &str| Some((Kind::Tests, s.to_owned()));
    let b = |s: &str| Some((Kind::Build, s.to_owned()));
    match prog.as_str() {
        "env" | "time" => wrapped(rest),
        "cargo" => {
            let r = skip_options(rest, &["-C", "--config", "-Z", "--color"]);
            match bare(r)? {
                "test" | "t" => t("cargo test"),
                "nextest" if matches!(bare(&r[1..]), Some("run" | "r")) => t("cargo nextest"),
                "build" | "b" => b("cargo build"),
                "check" | "c" => b("cargo check"),
                "clippy" => b("cargo clippy"),
                _ => None,
            }
        }
        "npm" => {
            let r = skip_options(rest, &["--prefix", "-w", "--workspace", "-C"]);
            match bare(r)? {
                "test" | "t" | "tst" => t("npm test"),
                "run" | "run-script" => {
                    let s = bare(skip_options(&r[1..], &["-w", "--workspace"]))?;
                    let kind = script_kind(s)?;
                    Some((kind, if s == "test" { "npm test".to_owned() } else { format!("npm run {s}") }))
                }
                "exec" | "x" => wrapped(skip_options(&r[1..], &["-w", "--workspace", "-p", "--package"])),
                _ => None,
            }
        }
        "pnpm" | "yarn" | "bun" => {
            let mut r = skip_options(rest, &["-C", "--dir", "--filter", "-F", "--cwd", "--workspace-dir"]);
            if prog == "yarn" && bare(r) == Some("workspace") {
                r = r.get(2..).unwrap_or(&[]);
            }
            let sub = bare(r)?;
            match sub {
                "test" | "t" => Some((Kind::Tests, format!("{prog} test"))),
                "build" if prog == "bun" => b("bun build"),
                "run" => {
                    let s = bare(skip_options(&r[1..], &["--filter", "-F"]))?;
                    Some((script_kind(s)?, format!("{prog} {s}")))
                }
                "exec" | "dlx" | "x" => wrapped(skip_options(&r[1..], &["-p", "--package"])),
                "vitest" | "jest" | "tsc" => wrapped(r),
                s => Some((script_kind(s)?, format!("{prog} {s}"))),
            }
        }
        "npx" | "pnpx" | "bunx" => wrapped(skip_options(rest, &["-p", "--package"])),
        "uv" | "poetry" | "pipenv" if bare(rest) == Some("run") => wrapped(skip_options(&rest[1..], &["--with", "--python", "-p"])),
        "python" | "python3" | "py" => {
            let at = rest.iter().position(|w| !w.quoted && w.text == "-m")?;
            match bare(&rest[at + 1..])? {
                "pytest" => t("pytest"),
                "unittest" => t("unittest"),
                _ => None,
            }
        }
        "pytest" | "py.test" => t("pytest"),
        // Node's own runner: its flag stands before any file (after one, it is the program's own).
        "node" => {
            let mut words = rest.iter();
            while let Some(w) = words.next().filter(|w| !w.quoted && w.text.starts_with('-')) {
                match w.text.as_str() {
                    "--test" => return t("node --test"),
                    "-r" | "--require" | "--import" | "--loader" | "--experimental-loader" | "-C" | "--conditions" => {
                        words.next();
                    }
                    _ => {}
                }
            }
            None
        }
        "deno" => (bare(rest)? == "test").then(|| (Kind::Tests, "deno test".to_owned())),
        "vitest" => t("vitest"),
        "jest" => t("jest"),
        "tsc" => b("tsc"),
        "go" => match bare(rest)? {
            "test" => t("go test"),
            "build" => b("go build"),
            _ => None,
        },
        "dotnet" => match bare(rest)? {
            "test" => t("dotnet test"),
            "build" => b("dotnet build"),
            _ => None,
        },
        "make" | "gmake" | "mingw32-make" => {
            let mut targets = Vec::new();
            let mut i = 0;
            while let Some(w) = rest.get(i) {
                let s = w.text.as_str();
                i += 1;
                if w.quoted {
                    return None;
                }
                if matches!(s, "-C" | "-f" | "--directory" | "--file") || (s == "-j" && rest.get(i).is_some_and(|n| n.text.chars().all(|c| c.is_ascii_digit()))) {
                    i += 1;
                } else if !s.starts_with('-') && !s.contains('=') {
                    targets.push(s);
                }
            }
            if targets.iter().any(|s| !matches!(*s, "all" | "build" | "clean" | "test")) {
                return None;
            }
            if targets.contains(&"test") {
                t("make test")
            } else if targets.is_empty() {
                b("make")
            } else {
                let last = targets.iter().rev().find(|s| **s != "clean")?;
                b(&format!("make {last}"))
            }
        }
        _ => None,
    }
}

/// A run a tab made, as the agent's adapter saw it: one check of one tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The tool call's id.
    pub call: String,
    pub kind: Kind,
    pub runner: String,
    /// The command's first line, capped (the Spy plan's D4).
    pub command: String,
    /// The folder it ran in.
    pub cwd: Option<String>,
    /// Unix ms.
    pub started: Option<u64>,
    pub ended: Option<u64>,
    pub outcome: Outcome,
}
