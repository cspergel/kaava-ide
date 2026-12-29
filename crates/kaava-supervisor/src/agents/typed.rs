//! An agent typed at a shell's prompt, as its process says: found under the shell by its program's name,
//! and asked for its arguments and its folder (the shell may have moved since the tab opened). What its
//! arguments go on with is its adapter's to tell ([`super::Adapter::resumes`]). Read-only.

use std::{collections::HashSet, path::Path};

use super::{claude::shell_claude::process, codex::rollout::Meta};

/// The conversation a typed command goes on with, if it can be told now: under the agent's folder, for one
/// started in a folder at a time (Unix ms), but for those other tabs are linked to.
pub type Resumes = Box<dyn Fn(&Path, &str, u64, &HashSet<String>) -> Option<Meta> + Send>;

/// The agent running under a shell: its pid and creation time, arguments and folder.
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
    /// Waits for it to exit.
    pub fn wait(&self) {
        if let Some(h) = process::Handle::open(self.pid, self.start) {
            h.wait();
        }
    }
}

/// Which of several processes of one name under a shell is the one typed there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Newest,
    /// The first: the others are ones it started itself.
    First,
}

/// The `name` started under shell process `(pid, start)`.
pub fn running(shell: (u32, u64), name: &str, which: Which) -> Option<Running> {
    let table = process::table();
    let parents = table.iter().map(|(pid, (parent, _))| (*pid, *parent)).collect();
    let mut best: Option<(u32, u64)> = None;
    for (&pid, (_, its)) in &table {
        if !its.eq_ignore_ascii_case(name) {
            continue;
        }
        let Some(start) = process::started(pid) else { continue };
        let up = super::claude::shell_claude::chain(pid, start, &parents, &process::started);
        if up.contains(&shell) && best.is_none_or(|(_, s)| if which == Which::Newest { start > s } else { start < s }) {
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
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::agents::codex::fold_dir;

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
