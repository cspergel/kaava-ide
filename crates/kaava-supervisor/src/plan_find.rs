//! Run plan… (the walkthrough; [`kaava_ipc::FEATURE_PLAN_FIND`]): a project folder's plan files and
//! its shape, for the desktop's Plan step (the newest preselected, its title and first lines shown)
//! and its Team step's suggestion (pure local rules on the desktop: no model call, no tokens).
//!
//! Read-only and capped, one walk of the folder's names and metadata ([`ENTRIES_MAX`] entries,
//! [`DEPTH_MAX`] deep; dot folders and generated folders never entered), and the first
//! [`HEAD_READ_MAX`] bytes of the newest [`READ_MAX`] plan files, each opened for reading only. No
//! git, no write, no link followed out of the folder (a link is not entered).

use std::{collections::HashMap, io::Read, path::Path, time::UNIX_EPOCH};

use kaava_ipc::plan_find::{DEPTH_MAX, ENTRIES_MAX, EXTS_MAX, ExtCount, FOUND_MAX, FoundPlan, HEAD_READ_MAX, READ_MAX, RepoShape, TOP_MAX, is_plan, read_plan};

use crate::plan_survey::GENERATED;

/// Folders whose images are mockups.
const MOCKUP_DIRS: [&str; 3] = ["mockups", "designs", "wireframes"];
const IMAGES: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "svg"];

/// The first `max` bytes of `p` as text (a cut character dropped; not UTF-8: none).
fn head(p: &Path, max: u64) -> Option<String> {
    let mut b = Vec::new();
    std::fs::File::open(p).ok()?.take(max).read_to_end(&mut b).ok()?;
    match String::from_utf8(b) {
        Ok(s) => Some(s),
        Err(e) => {
            let ok = e.utf8_error().valid_up_to();
            e.utf8_error().error_len().is_none().then(|| String::from_utf8_lossy(&e.into_bytes()[..ok]).into_owned())
        }
    }
}

/// What one walk of `folder` found: the plan files (relative path, size, modified ms) and the shape.
fn walk(folder: &Path) -> (Vec<(String, u64, u64)>, RepoShape) {
    let mut shape = RepoShape::default();
    let mut plans = Vec::new();
    let mut exts: HashMap<String, u32> = HashMap::new();
    let mut looked = 0usize;
    // (dir, its path relative to the folder, depth, inside a mockups folder)
    let mut stack = vec![(folder.to_path_buf(), String::new(), 0usize, false)];
    while let Some((dir, rel, depth, mock)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            looked += 1;
            if looked > ENTRIES_MAX {
                shape.capped = true;
                break;
            }
            let Some(name) = e.file_name().to_str().map(str::to_owned) else { continue };
            let Ok(kind) = e.file_type() else { continue };
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if kind.is_dir() {
                let low = name.to_ascii_lowercase();
                if name.starts_with('.') || GENERATED.contains(&low.as_str()) {
                    continue;
                }
                if depth == 0 && shape.top.len() < TOP_MAX {
                    shape.top.push(name.clone());
                }
                if depth + 1 < DEPTH_MAX {
                    stack.push((e.path(), path, depth + 1, mock || MOCKUP_DIRS.contains(&low.as_str())));
                }
            } else if kind.is_file() {
                shape.files += 1;
                let ext = name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
                if mock && IMAGES.contains(&ext.as_str()) {
                    shape.mockups = true;
                }
                if !ext.is_empty() && ext.len() <= 8 {
                    *exts.entry(ext).or_default() += 1;
                }
                if is_plan(&path)
                    && let Ok(m) = e.metadata()
                {
                    let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
                    plans.push((path, m.len(), modified));
                }
            }
        }
        if shape.capped {
            break;
        }
    }
    let mut exts: Vec<ExtCount> = exts.into_iter().map(|(ext, files)| ExtCount { ext, files }).collect();
    exts.sort_by(|a, b| b.files.cmp(&a.files).then_with(|| a.ext.cmp(&b.ext)));
    exts.truncate(EXTS_MAX);
    shape.exts = exts;
    shape.top.sort();
    (plans, shape)
}

/// The reply to `plan_find` for folder `path` (absolute, checked by the server).
pub fn reply(path: &str) -> kaava_ipc::ServerMsg {
    let folder = Path::new(path);
    let (mut plans, repo) = walk(folder);
    // Newest first; the same time by path, so a reply is the same for the same folder.
    plans.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let more = plans.len().saturating_sub(FOUND_MAX) as u32;
    let files = plans
        .into_iter()
        .take(FOUND_MAX)
        .enumerate()
        .map(|(i, (rel, bytes, modified))| {
            let read = (i < READ_MAX).then(|| head(&folder.join(rel.replace('/', "\\")), HEAD_READ_MAX)).flatten();
            let (title, lines, phases, tasks) = read.as_deref().map(read_plan).unwrap_or_default();
            FoundPlan { path: rel, bytes, modified, title, lines, phases, tasks }
        })
        .collect();
    kaava_ipc::ServerMsg::PlanFound { path: path.to_owned(), files, more, repo }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn finds_the_plans_and_the_shape_and_writes_nothing() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        put(r, "docs/plans/2026-11-01-a.md", "# Offline\n\nKeep articles.\n## Phase 1\n- [ ] one\n");
        put(r, "plans/b.md", "# B\n");
        put(r, "launch.plan.md", "text\n");
        put(r, "PLAN.md", "# Top\n");
        put(r, "README.md", "# Readme\n");
        put(r, "src/ui/app.tsx", "x");
        put(r, "src/server.rs", "x");
        put(r, "docs/mockups/home.png", "x");
        put(r, "node_modules/x/plan.md", "# never\n");
        put(r, ".git/PLAN.md", "# never\n");
        let kaava_ipc::ServerMsg::PlanFound { files, more, repo, .. } = reply(&r.to_string_lossy()) else { panic!("not plan_found") };
        let mut found: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        found.sort();
        assert_eq!(found, ["PLAN.md", "docs/plans/2026-11-01-a.md", "launch.plan.md", "plans/b.md"]);
        assert_eq!(more, 0);
        let a = files.iter().find(|f| f.path.starts_with("docs/plans")).unwrap();
        assert_eq!((a.title.as_deref(), a.lines.first().map(String::as_str), a.phases, a.tasks), (Some("Offline"), Some("Keep articles."), 1, 1));
        assert_eq!(repo.files, 8, "node_modules and .git are not entered");
        assert!(repo.mockups);
        assert_eq!(repo.top, ["docs", "plans", "src"]);
        assert!(repo.exts.iter().any(|e| e.ext == "md" && e.files == 5));
        assert_eq!(std::fs::read_to_string(r.join("PLAN.md")).unwrap(), "# Top\n");
    }

    #[test]
    fn a_folder_with_none_or_not_there_finds_none() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "src/main.rs", "fn main() {}\n");
        let kaava_ipc::ServerMsg::PlanFound { files, repo, .. } = reply(&d.path().to_string_lossy()) else { panic!() };
        assert!(files.is_empty());
        assert_eq!((repo.files, repo.mockups), (1, false));
        let kaava_ipc::ServerMsg::PlanFound { files, repo, .. } = reply(&d.path().join("gone").to_string_lossy()) else { panic!() };
        assert!(files.is_empty() && repo == RepoShape::default());
    }
}
