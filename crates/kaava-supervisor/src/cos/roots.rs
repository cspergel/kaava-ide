//! Where a Chief of Staff lead writes (the plan's "E2E fixes, 2026-11-28", B2 and B3): a lead
//! started as `claude --worktree <name>` works in `<repo>\.claude\worktrees\<name>\`, and writes the
//! spec, the tickets, the plan, its reports and the log there, not in the main checkout. Kaava then
//! reads those there ([`crate::cos::watch::CosHub`]), and the team's approved agent files go there
//! too (`agent_files::preview`'s mirror). **Observed 2026-11-28** (the E2E run 2, Claude Code
//! 2.1.330): agent files are not hot-reloaded into a running session, from either folder; Claude
//! reads them when a session starts. The mirror stays because the lead's conversation, resumed in
//! its worktree after the Approve (the desktop's Load the team), reads its own tree's files.
//!
//! Pure and read-only: paths in, a folder out. Only a worktree **of the project's own repository**
//! is ever named, and only one that exists.

use std::path::{Path, PathBuf};

use crate::{agents::claude::worktree, repo::fold};

/// The folder in a lead tab's own worktree that stands for project folder `project` (the project's
/// place in its repository, in the worktree), or none: the tab works in no worktree of the
/// project's repository, or that folder isn't there.
///
/// The worktree is the one holding `link` (the folder Claude's own link names, which is where it
/// works), else `<repo of cwd>\.claude\worktrees\<name>` for the tab's start folder `cwd` and its
/// worktree `name` (an isolated session's).
pub fn worktree_root(project: &Path, cwd: Option<&Path>, link: Option<&Path>, name: Option<&str>) -> Option<PathBuf> {
    // A Resume starts in the worktree itself (E2E run 2): its start folder names it too.
    let top = match link.and_then(worktree::worktree_home).or_else(|| cwd.and_then(worktree::worktree_home)) {
        Some(h) => h.top,
        None => worktree::folder(&worktree::repo_root(cwd?)?, name?),
    };
    let home = worktree::worktree_home(&top)?;
    // The project's repository: the nearest one up from it that isn't itself this worktree.
    let repo = worktree::repo_root(project).filter(|r| fold(r) != fold(&top)).unwrap_or_else(|| project.to_path_buf());
    if fold(&home.repo) != fold(&repo) {
        return None;
    }
    let sub = project.strip_prefix(&repo).ok()?;
    let at = if sub.as_os_str().is_empty() { top } else { top.join(sub) };
    at.is_dir().then_some(at)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn repo() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().join("shop");
        fs::create_dir_all(r.join(".git")).unwrap();
        (d, r)
    }

    #[test]
    fn a_lead_in_its_own_worktree_is_read_there_and_only_in_the_projects_repository() {
        let (_d, r) = repo();
        let wt = worktree::folder(&r, "kaava-s03-cos-offline");
        fs::create_dir_all(wt.join("src")).unwrap();
        // From the isolated session's start folder and its worktree's name.
        assert_eq!(worktree_root(&r, Some(&r), None, Some("kaava-s03-cos-offline")), Some(wt.clone()));
        // From Claude's link, which names a folder inside the worktree.
        assert_eq!(worktree_root(&r, None, Some(&wt.join("src")), None), Some(wt.clone()));
        // A project in a subfolder of the repository: the same subfolder in the worktree.
        fs::create_dir_all(r.join("api")).unwrap();
        assert_eq!(worktree_root(&r.join("api"), Some(&r), None, Some("kaava-s03-cos-offline")), None, "not there in the worktree");
        fs::create_dir_all(wt.join("api")).unwrap();
        assert_eq!(worktree_root(&r.join("api"), Some(&r.join("api")), None, Some("kaava-s03-cos-offline")), Some(wt.join("api")));
        // No worktree: a plain tab, a worktree that isn't there, another repository's.
        assert_eq!(worktree_root(&r, Some(&r), None, None), None);
        assert_eq!(worktree_root(&r, Some(&r), None, Some("gone")), None);
        let (_e, other) = repo();
        let theirs = worktree::folder(&other, "kaava-s01");
        fs::create_dir_all(&theirs).unwrap();
        assert_eq!(worktree_root(&r, None, Some(&theirs), None), None, "another repository's worktree is never read");
        assert_eq!(worktree_root(&r, Some(&other), None, Some("kaava-s01")), None);
    }

    /// E2E run 2 (2026-11-28): the lead resumed (in its worktree now, `resume.rs`) is still read
    /// there, from its start folder alone, before or without its link; another repository's never.
    #[test]
    fn a_resumed_lead_started_in_its_worktree_is_read_there() {
        let (_d, r) = repo();
        let wt = worktree::folder(&r, "kaava-s03-cos-offline");
        fs::create_dir_all(wt.join("src")).unwrap();
        assert_eq!(worktree_root(&r, Some(&wt), None, None), Some(wt.clone()));
        assert_eq!(worktree_root(&r, Some(&wt.join("src")), None, Some("kaava-s03-cos-offline")), Some(wt.clone()));
        let (_e, other) = repo();
        let theirs = worktree::folder(&other, "kaava-s01");
        fs::create_dir_all(&theirs).unwrap();
        assert_eq!(worktree_root(&r, Some(&theirs), None, None), None);
    }
}
