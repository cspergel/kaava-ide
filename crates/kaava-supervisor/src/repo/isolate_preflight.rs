//! The folder checks before any isolated session, whichever agent makes its worktree (the
//! adapters plan, Task A4; repo safety's N13): never in a network folder, never in one OneDrive or
//! Dropbox syncs. Moved from `agents/claude/worktree.rs`, unchanged; an adapter's own `plan`
//! (Claude's names `.claude/worktrees/<name>` and checks its length) runs them first. Reads only
//! the path and the drive's type.

use std::path::{Component, Path, PathBuf, Prefix};

/// A share (`\\server\share`, `\\?\UNC\…`) or a mapped network drive.
pub(crate) fn is_network(root: &Path) -> bool {
    let Some(Component::Prefix(p)) = root.components().next() else { return false };
    let drive = match p.kind() {
        Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => return true,
        _ => return false,
    };
    const DRIVE_REMOTE: u32 = 4;
    let root: Vec<u16> = format!("{}:\\", drive as char).encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated wide string that outlives the call.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

/// What syncs `root`, if anything: one of the `onedrive` folders, or a Dropbox folder (`Dropbox`,
/// or a team's `Dropbox (Name)`).
pub(crate) fn synced(root: &Path, onedrive: &[PathBuf]) -> Option<&'static str> {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let r = norm(root);
    if onedrive.iter().map(|d| norm(d)).any(|d| !d.is_empty() && (r == d || r.starts_with(&format!("{d}\\")))) {
        return Some("OneDrive");
    }
    let dropbox = |n: String| n == "dropbox" || n.starts_with("dropbox (");
    root.components().any(|c| matches!(c, Component::Normal(n) if dropbox(n.to_string_lossy().to_lowercase()))).then_some("Dropbox")
}
