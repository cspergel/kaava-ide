//! `kaava-statusline`: the status-line command the user may add to their own Claude settings (the
//! quota forecaster plan, §2.3). Kaava shows the line to add; it never writes it.
//!
//! ```text
//! kaava-statusline [--dir <folder>]                       writes the sample, prints nothing
//! kaava-statusline [--dir <folder>] --tee                 ... and copies stdin to stdout, byte for byte
//! kaava-statusline [--dir <folder>] --then <program> [<arg>...]
//!                                                         ... and runs the user's own command with the
//!                                                         same stdin, passing its stdout, stderr and
//!                                                         exit code through unchanged
//! ```
//!
//! - **`--tee`** is for a shell pipe into the user's command (Git Bash: `kaava-statusline --tee |
//!   their-command`): no shell of Kaava's starts, and the pipe's exit code is theirs. Exit 0.
//! - **`--then`** runs `<program>` with `<arg>`s directly (no shell), with stdin fed from the bytes
//!   read, and stdout and stderr inherited, so their bytes reach Claude Code untouched. It is for
//!   PowerShell, which re-encodes text piped between programs. Its exit code is the program's; 127
//!   if it could not be started.
//! - The sample ([`kaava_statusline::Sample`]) goes to `--dir`, else
//!   `%LOCALAPPDATA%\Kaava\usage\statusline`. Input that is not usable JSON writes nothing, and the
//!   user's line runs as ever. Nothing is read but stdin, and there is no network call.

use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

enum Mode {
    Quiet,
    Tee,
    Then(OsString, Vec<OsString>),
}

struct Args {
    dir: Option<PathBuf>,
    mode: Mode,
}

const USAGE: &str = "usage: kaava-statusline [--dir <folder>] [--tee | --then <program> [<arg>...]]";

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Args, String> {
    let mut dir = None;
    let mut mode = Mode::Quiet;
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--dir") => dir = Some(PathBuf::from(args.next().ok_or("--dir needs a folder")?)),
            Some("--tee") if matches!(mode, Mode::Quiet) => mode = Mode::Tee,
            Some("--then") if matches!(mode, Mode::Quiet) => {
                let program = args.next().ok_or("--then needs a command")?;
                // Everything after the program is its own, flags included.
                return Ok(Args { dir, mode: Mode::Then(program, args.collect()) });
            }
            _ => return Err(format!("unexpected argument {a:?}")),
        }
    }
    Ok(Args { dir, mode })
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Writes the sample, if the input has one; a failure is said on stderr (which Claude Code logs
/// under `--debug`) and changes nothing else.
fn record(input: &[u8], dir: Option<PathBuf>) {
    let Some(sample) = kaava_statusline::sample_from(input, now_ms()) else { return };
    let Some(dir) = dir.or_else(kaava_statusline::default_dir) else { return };
    if let Err(e) = kaava_statusline::write_sample(&dir, &sample) {
        eprintln!("kaava-statusline: could not write the sample: {e}");
    }
}

fn main() -> ExitCode {
    let args = match parse(std::env::args_os().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("kaava-statusline: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut input = Vec::new();
    // A stdin that cannot be read is an empty one: the user's command still runs.
    let _ = io::stdin().lock().read_to_end(&mut input);
    match args.mode {
        Mode::Quiet => {
            record(&input, args.dir);
            ExitCode::SUCCESS
        }
        Mode::Tee => {
            record(&input, args.dir);
            // The command after the pipe may exit without reading: a broken pipe is not an error.
            let mut out = io::stdout().lock();
            let _ = out.write_all(&input).and_then(|()| out.flush());
            ExitCode::SUCCESS
        }
        Mode::Then(program, rest) => {
            let child = Command::new(&program).args(&rest).stdin(Stdio::piped()).stdout(Stdio::inherit()).stderr(Stdio::inherit()).spawn();
            let mut child = match child {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("kaava-statusline: could not start {program:?}: {e}");
                    record(&input, args.dir);
                    return ExitCode::from(127);
                }
            };
            // Fed from a thread, so a command that reads its stdin late (or never) cannot hold up
            // the sample; the pipe closes when the thread ends, as Claude Code's own would.
            let feed = child.stdin.take().map(|mut stdin| {
                let bytes = input.clone();
                std::thread::spawn(move || {
                    let _ = stdin.write_all(&bytes);
                })
            });
            record(&input, args.dir);
            let status = child.wait();
            if let Some(f) = feed {
                let _ = f.join();
            }
            match status {
                // Windows exit codes are 32 bits; std::process::exit passes them on whole.
                Ok(s) => std::process::exit(s.code().unwrap_or(1)),
                Err(e) => {
                    eprintln!("kaava-statusline: lost the command: {e}");
                    ExitCode::from(1)
                }
            }
        }
    }
}
