//! A stand-in for `git.exe` (tests/project_create.rs): what New project's `git init` step does with
//! a git that misbehaves. In its working directory it makes `.git\HEAD`, as `git init` does, and
//! then, by `KAAVA_FAKE_GIT` (no `GIT_` prefix, so the step's scrub leaves it):
//! - unset: nothing more (a good init);
//! - `extra`: also writes `stray.txt` beside `.git` (the folder holds more than `.git`);
//! - `gitfile`: makes `.git` a `gitdir:` file instead (a repository elsewhere);
//! - `fail`: prints a line on stderr and exits 1, writing nothing;
//! - `hang`: sleeps 60 s first (the timeout's kill);
//! - `record:<file>`: writes its arguments and every `GIT_*` variable it was given to `<file>`,
//!   one a line, then inits.
use std::io::Write;

fn main() {
    let mode = std::env::var("KAAVA_FAKE_GIT").unwrap_or_default();
    if mode == "fail" {
        eprintln!("fatal: cannot init here");
        std::process::exit(1);
    }
    if mode == "hang" {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
    if let Some(out) = mode.strip_prefix("record:") {
        let mut f = std::fs::File::create(out).unwrap();
        for a in std::env::args().skip(1) {
            writeln!(f, "arg {a}").unwrap();
        }
        for (k, _) in std::env::vars_os() {
            let k = k.to_string_lossy().into_owned();
            if k.to_ascii_uppercase().starts_with("GIT_") {
                writeln!(f, "env {k}").unwrap();
            }
        }
        writeln!(f, "cwd {}", std::env::current_dir().unwrap().display()).unwrap();
    }
    if mode == "gitfile" {
        std::fs::write(".git", "gitdir: C:/elsewhere/.git\n").unwrap();
        return;
    }
    std::fs::create_dir(".git").unwrap();
    std::fs::write(".git/HEAD", "ref: refs/heads/main\n").unwrap();
    if mode == "extra" {
        std::fs::write("stray.txt", "x").unwrap();
    }
}
