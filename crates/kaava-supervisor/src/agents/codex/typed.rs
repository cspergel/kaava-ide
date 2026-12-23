//! A Codex typed at a shell's prompt (the user's iPhone, 2026-12-22: no chat for a Codex started with
//! `codex resume --last`). A new session is linked by its new rollout ([`super::link`]), but a resumed
//! one makes no file: it appends to its own. So the running Codex is asked for its arguments and its
//! folder (the shell may have moved since the tab opened), and what it resumes is told from those:
//! - `resume <id>`: that conversation;
//! - `resume --last`: the folder's last written one, as Codex picks it;
//! - `resume` (its picker) or a name: the one conversation of the folder written since it started, so
//!   linked at its first sign of life.
//!
//! **Ambiguous is not linked:** two that fit are none. Codex 0.180 runs every session in one shared
//! background process, so who holds a rollout open says nothing about the tab. Read-only.

use std::{collections::HashSet, path::Path};

use super::{
    fold_dir,
    rollout::{self, First, Meta},
};
use crate::agents::{claude::shell_claude::process, clock};

/// The most rollouts whose first line one look reads.
const LOOK: usize = 60;

/// What a Codex's arguments ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wants {
    /// A new session (or a fork, which is one): linked by its rollout.
    New,
    Resume(String),
    /// `resume --last`; `all`: from any folder.
    Last { all: bool },
    /// Codex's own picker, or a name.
    Picked { all: bool },
}

/// What `args` (after the program) ask for.
pub fn wants(args: &[String]) -> Wants {
    let Some(at) = args.iter().position(|a| a == "resume") else { return Wants::New };
    // A `resume` that is a prompt's or an option's word, not the command: options alone come before it.
    if at > 0 && !args[..at].iter().any(|a| a.starts_with('-')) {
        return Wants::New;
    }
    let rest = &args[at + 1..];
    if let Some(id) = rest.iter().find(|a| crate::state::records::is_uuid(&a.to_ascii_lowercase())) {
        return Wants::Resume(id.to_ascii_lowercase());
    }
    let all = rest.iter().any(|a| a == "--all");
    if rest.iter().any(|a| a == "--last") { Wants::Last { all } } else { Wants::Picked { all } }
}

/// The conversation `wants` means for a Codex started at `since` (Unix ms) in folder `cwd`, if it can be
/// told now; `taken`: those other tabs are linked to.
pub fn find(home: &Path, wants: &Wants, cwd: &str, since: u64, taken: &HashSet<String>) -> Option<Meta> {
    let all = match wants {
        Wants::New => return None,
        Wants::Resume(id) => {
            return match rollout::read_first(&rollout::find(home, id)?) {
                First::Meta(m) => Some(m),
                _ => None,
            };
        }
        Wants::Last { all } | Wants::Picked { all } => *all,
    };
    let mut files = Vec::new();
    for day in rollout::sorted_desc(&home.join(rollout::SESSIONS)).iter().flat_map(|y| rollout::sorted_desc(y)).flat_map(|m| rollout::sorted_desc(&m)) {
        for e in std::fs::read_dir(day).into_iter().flatten().flatten() {
            if e.file_name().to_str().and_then(rollout::name_id).is_none_or(|(_, zst)| zst) {
                continue;
            }
            // Asked of the file, not of its folder's list, which lags while it is held open.
            if let Ok(t) = std::fs::metadata(e.path()).and_then(|m| m.modified()) {
                files.push((clock::ms(t), e.path()));
            }
        }
    }
    files.sort_by(|a, b| b.cmp(a));
    let folder = fold_dir(cwd);
    // Newest first. One that began after this Codex did is another's new session.
    let mut last = None;
    let mut written = Vec::new();
    let mut others = false;
    for (at, path) in files.into_iter().take(LOOK) {
        if at < since && (last.is_some() || matches!(wants, Wants::Picked { .. })) {
            break;
        }
        let First::Meta(m) = rollout::read_first(&path) else { continue };
        if !m.interactive || m.at_ms >= since || !(all || fold_dir(&m.cwd) == folder) {
            continue;
        }
        if at < since {
            last = Some(m);
        } else if taken.contains(&m.id) {
            others = true;
        } else {
            written.push(m);
        }
    }
    match (written.len(), wants) {
        (1, _) => written.pop(),
        // With another tab's written meanwhile, which was last when this one looked can't be told.
        (0, Wants::Last { .. }) if !others => last,
        _ => None,
    }
}

/// The Codex running under process `shell`: its pid and creation time, arguments and folder.
pub struct Running {
    pub pid: u32,
    pub start: u64,
    pub args: Vec<String>,
    pub cwd: Option<String>,
}

impl Running {
    /// When it started (Unix ms).
    pub fn since(&self) -> u64 {
        (self.start / 10_000).saturating_sub(11_644_473_600_000)
    }
    pub fn lives(&self) -> bool {
        process::started(self.pid) == Some(self.start)
    }
}

/// The `codex.exe` started under shell process `(pid, start)`: the newest, if there are more.
pub fn running(shell: (u32, u64)) -> Option<Running> {
    let table = process::table();
    let parents = table.iter().map(|(pid, (parent, _))| (*pid, *parent)).collect();
    let mut best: Option<(u32, u64)> = None;
    for (&pid, (_, name)) in &table {
        if !name.eq_ignore_ascii_case("codex.exe") {
            continue;
        }
        let Some(start) = process::started(pid) else { continue };
        let up = crate::agents::claude::shell_claude::chain(pid, start, &parents, &process::started);
        if up.contains(&shell) && best.is_none_or(|(_, s)| start > s) {
            best = Some((pid, start));
        }
    }
    let (pid, start) = best?;
    let (line, cwd) = process::parameters(pid)?;
    let args = crate::shell_profiles::split_command_line(&line).into_iter().skip(1).collect();
    Some(Running { pid, start, args, cwd })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }
    fn id(n: u8) -> String {
        format!("01a2a0f5-ca98-7a42-9c77-b389da6d8d{n:02x}")
    }
    /// A session of folder `cwd`, begun at `began` and last written at `written` (Unix ms).
    fn session(home: &Path, n: u8, cwd: &str, began: u64, written: u64, more: &str) {
        let day = home.join("sessions/2026/12/22");
        std::fs::create_dir_all(&day).unwrap();
        let p = day.join(format!("rollout-2026-12-22T22-33-{n:02}-{}.jsonl", id(n)));
        let t = clock_text(began);
        std::fs::write(&p, format!("{}\n", serde_json::json!({ "timestamp": t, "type": "session_meta", "payload": { "id": id(n), "timestamp": t, "cwd": cwd, "source": "vscode", "originator": more, "thread_source": "user" } }))).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_modified(UNIX_EPOCH + Duration::from_millis(written)).unwrap();
    }
    /// 2026-12-22T00:00:00Z plus `ms`.
    const DAY: u64 = 1_797_897_600_000;
    fn clock_text(ms: u64) -> String {
        let s = (ms - DAY) / 1000;
        format!("2026-12-22T{:02}:{:02}:{:02}.000Z", s / 3600, s / 60 % 60, s % 60)
    }
    const TUI: &str = "codex-tui";

    #[test]
    fn the_arguments_say_what_is_resumed() {
        assert_eq!(wants(&[]), Wants::New);
        assert_eq!(wants(&args("fix the tests")), Wants::New);
        assert_eq!(wants(&args("please resume the work")), Wants::New);
        assert_eq!(wants(&args(&format!("fork {}", id(1)))), Wants::New);
        assert_eq!(wants(&args(&format!("resume {}", id(1).to_uppercase()))), Wants::Resume(id(1)));
        assert_eq!(wants(&args(&format!("-m gpt resume --yolo {}", id(1)))), Wants::Resume(id(1)));
        assert_eq!(wants(&args("resume --last")), Wants::Last { all: false });
        assert_eq!(wants(&args("resume --all --last")), Wants::Last { all: true });
        assert_eq!(wants(&args("resume")), Wants::Picked { all: false });
        assert_eq!(wants(&args("resume my-session")), Wants::Picked { all: false });
    }

    #[test]
    fn the_last_is_the_folders_last_written_and_none_when_it_cannot_be_told() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        let (t, none) = (DAY + 10_000_000, HashSet::new());
        let last = Wants::Last { all: false };
        session(h, 1, r"C:\w", DAY, t - 9_000, TUI);
        session(h, 2, r"C:\w", DAY, t - 5_000, TUI);
        session(h, 3, r"C:\other", DAY, t - 1_000, TUI);
        session(h, 4, r"C:\w", DAY, t - 500, "codex_work_desktop");
        let got = |w: &Wants, taken: &HashSet<String>| find(h, w, r"c:\W\", t, taken).map(|m| m.id);
        assert_eq!(got(&last, &none), Some(id(2)));
        assert_eq!(got(&Wants::Last { all: true }, &none), Some(id(3)));
        assert_eq!(got(&Wants::Resume(id(1)), &none), Some(id(1)));
        assert_eq!(got(&Wants::New, &none), None);
        // Another tab's session, written since: which was the last one can't be told.
        session(h, 5, r"C:\w", DAY, t + 1_000, TUI);
        assert_eq!(got(&last, &[id(5)].into()), None);
        // Written since and nobody's: this one's.
        assert_eq!(got(&last, &none), Some(id(5)));
        session(h, 6, r"C:\w", DAY, t + 2_000, TUI);
        assert_eq!(got(&last, &none), None, "two fit");
    }

    #[test]
    fn a_picked_one_is_told_by_its_first_new_line() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        let (t, none) = (DAY + 10_000_000, HashSet::new());
        let picked = Wants::Picked { all: false };
        session(h, 1, r"C:\w", DAY, t - 5_000, TUI);
        // A new session, begun after this Codex: another tab's.
        session(h, 2, r"C:\w", t + 1_000, t + 2_000, TUI);
        assert_eq!(find(h, &picked, r"C:\w", t, &none), None);
        session(h, 3, r"C:\w", DAY, t + 3_000, TUI);
        assert_eq!(find(h, &picked, r"C:\w", t, &none).map(|m| m.id), Some(id(3)));
        assert_eq!(find(h, &picked, r"C:\w", t, &[id(3)].into()), None);
    }

    /// This test's own process, as Windows has it: its arguments and its folder.
    #[test]
    fn a_processs_arguments_and_folder_are_its_own() {
        let (line, cwd) = process::parameters(std::process::id()).unwrap();
        let exe = std::env::current_exe().unwrap();
        assert!(line.contains(exe.file_stem().unwrap().to_str().unwrap()), "{line}");
        assert_eq!(fold_dir(&cwd.unwrap()), fold_dir(&std::env::current_dir().unwrap().to_string_lossy()));
        assert!(process::table().get(&std::process::id()).is_some_and(|(_, n)| exe.file_name().unwrap().eq_ignore_ascii_case(n)));
        assert!(SystemTime::now() > UNIX_EPOCH && process::parameters(0).is_none());
    }
}
