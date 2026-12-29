//! Codex's sessions as the neutral linker watches them ([`crate::agents::new_sessions`]; the adapters
//! plan, Task C2): one change notification on a home's `sessions\` folder and everything under it,
//! **names only** ([`DirWatch::start_tree_names`]): a new rollout or day folder wakes it, a rollout being
//! appended to never does. A wake lists only the day folders changed since the earliest tab's spawn
//! (their write time) and reads only the first line of a rollout it has not seen that was made since
//! then. A torn first line is read once more, [`RETRY_AFTER`] later (K9).

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use super::rollout::{self, First};
use crate::{
    agents::{
        clock,
        link::{AtPrompt, Report},
        new_sessions::{Found, SessionWatch, Source},
    },
    dir_watch::DirWatch,
};

/// How soon a torn first line is read again (once).
pub const RETRY_AFTER: Duration = Duration::from_millis(50);

/// Codex's rollouts.
pub struct Rollouts;

/// Codex's linker.
pub fn new(report: Report, at_prompt: AtPrompt) -> Arc<SessionWatch> {
    SessionWatch::new(&Rollouts, report, at_prompt)
}

impl Source for Rollouts {
    fn thread(&self) -> &'static str {
        "codex-link"
    }

    fn root(&self, home: &Path) -> PathBuf {
        home.join(rollout::SESSIONS)
    }

    fn watch(&self, root: &Path, fallback: Duration, poll: Duration, wake: Box<dyn Fn() + Send>) -> std::io::Result<DirWatch> {
        DirWatch::start_tree_names(root, fallback, poll, wake)
    }

    /// The day folders written since `since`, newest first, stopping at the first older one.
    fn look(&self, root: &Path, since: u64, skip: &dyn Fn(&Path) -> bool) -> Found {
        let mut out = Found::default();
        let recent = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| clock::ms(t) >= since);
        'years: for year in rollout::sorted_desc(root) {
            for month in rollout::sorted_desc(&year) {
                for day in rollout::sorted_desc(&month) {
                    if !recent(&day) {
                        break 'years;
                    }
                    out.listed += 1;
                    let Ok(rd) = std::fs::read_dir(&day) else { continue };
                    for e in rd.flatten() {
                        let p = e.path();
                        let plain = e.file_name().to_str().and_then(rollout::name_id).is_some_and(|(_, zst)| !zst);
                        if !plain || skip(&p) {
                            continue;
                        }
                        let made = e.metadata().ok().and_then(|m| m.created().ok()).unwrap_or(SystemTime::UNIX_EPOCH);
                        if clock::ms(made) < since { out.old.push(p) } else { out.new.push(p) }
                    }
                }
            }
        }
        out
    }

    fn read(&self, file: &Path) -> First {
        rollout::read_first(file)
    }

    fn retry(&self, reads: u32) -> Option<Duration> {
        (reads == 1).then_some(RETRY_AFTER)
    }
}
