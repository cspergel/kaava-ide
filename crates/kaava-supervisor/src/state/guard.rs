//! Where the state may live, and where a test may never touch it.
//!
//! - **The test guard** (gate E10): a test build (`cfg(test)`) or a process run with
//!   `KAAVA_TEST=1` refuses the user's real state folder, `%LOCALAPPDATA%\Kaava`, and anything
//!   under it. Tests and agents set `KAAVA_STATE_DIR` to a scratch folder; the refusal says so.
//!   Paths are compared after resolving both (made absolute, `.` and `..` resolved, links and
//!   letter case resolved for the part that exists) and case-insensitively, as NTFS compares them.
//! - **A network folder is refused** for the state database: SQLite's WAL needs a local disk
//!   (shared memory beside the file), and does not work on a network filesystem.
//!
//! Both are checked before anything is created in the folder (`main`), and again by every open
//! of the database ([`super::db::Db::open`]).

use std::{
    ffi::{OsStr, OsString},
    path::{Component, Path, PathBuf, Prefix},
};

use anyhow::{Result, bail};

/// Whether this process is a test: a test build, or `KAAVA_TEST=1`.
pub fn test_mode() -> bool {
    cfg!(test) || std::env::var_os("KAAVA_TEST").is_some_and(|v| v == "1")
}

/// Refuses `dir` as the state folder of a test (see the module docs), given this process's
/// environment.
pub fn check_not_real_state(dir: &Path) -> Result<()> {
    check_not_real_state_with(dir, test_mode(), std::env::var_os("LOCALAPPDATA").as_deref())
}

/// As [`check_not_real_state`], with the test mode and `LOCALAPPDATA` given.
pub fn check_not_real_state_with(dir: &Path, test_mode: bool, local_app_data: Option<&OsStr>) -> Result<()> {
    if !test_mode {
        return Ok(());
    }
    let Some(lad) = local_app_data.filter(|v| !v.is_empty()) else { return Ok(()) };
    let real = resolve(&PathBuf::from(lad).join("Kaava"));
    let asked = resolve(dir);
    if asked == real || asked.strip_prefix(&real).is_some_and(|rest| rest.starts_with('\\')) {
        bail!(
            "refusing the user's own Kaava state ({}) in a test (a test build, or KAAVA_TEST=1): set KAAVA_STATE_DIR to a scratch folder",
            dir.display()
        );
    }
    Ok(())
}

/// Refuses a state folder on a network path (see the module docs): a UNC path (`\\server\share`,
/// `\\?\UNC\…`, `\\localhost\c$` too) or a drive letter Windows says is remote.
pub fn check_local(dir: &Path) -> Result<()> {
    if is_network_path(dir) {
        bail!("the state folder {} is on a network path: state.db needs a local disk (SQLite's WAL does not work over a network); set KAAVA_STATE_DIR to a local folder", dir.display());
    }
    Ok(())
}

/// Both checks, for the state folder `dir`.
pub fn check_state_dir(dir: &Path) -> Result<()> {
    check_not_real_state(dir)?;
    check_local(dir)
}

pub fn is_network_path(dir: &Path) -> bool {
    let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    match abs.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => true,
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => drive_is_remote(letter),
            Prefix::DeviceNS(_) | Prefix::Verbatim(_) => false,
        },
        _ => false,
    }
}

fn drive_is_remote(letter: u8) -> bool {
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    const DRIVE_REMOTE: u32 = 4;
    let root: [u16; 4] = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: a NUL-terminated root path.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_REMOTE }
}

/// `p` resolved for comparison: absolute, with `.` and `..` resolved; the longest part that exists
/// canonicalized (links, 8.3 names and letter case resolved), the rest appended; without the
/// `\\?\` prefix; `\` separators, no trailing one; lower case.
fn resolve(p: &Path) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut parts: Vec<OsString> = Vec::new();
    let mut base = PathBuf::new();
    for c in abs.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => base.push(c.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(n) => parts.push(n.to_os_string()),
        }
    }
    // The deepest existing ancestor, canonicalized; the rest as given.
    let mut split = parts.len();
    let canonical = loop {
        let mut candidate = base.clone();
        candidate.extend(&parts[..split]);
        if let Ok(c) = std::fs::canonicalize(&candidate) {
            break c;
        }
        if split == 0 {
            break candidate;
        }
        split -= 1;
    };
    let mut full = canonical;
    full.extend(&parts[split..]);
    let s = full.to_string_lossy().replace('/', "\\");
    let s = s.strip_prefix(r"\\?\UNC\").map(|rest| format!(r"\\{rest}")).unwrap_or_else(|| s.strip_prefix(r"\\?\").unwrap_or(&s).to_owned());
    s.trim_end_matches('\\').to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary folder standing in for `%LOCALAPPDATA%`, with `Kaava\` in it.
    fn fake_local_app_data() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Kaava")).unwrap();
        dir
    }

    #[test]
    fn a_test_build_is_a_test() {
        assert!(test_mode(), "cfg(test) must count as a test whatever KAAVA_TEST says");
    }

    #[test]
    fn a_test_may_not_use_the_real_state_folder_however_it_is_spelled() {
        let lad = fake_local_app_data();
        let real = lad.path().join("Kaava");
        let upper = PathBuf::from(real.to_string_lossy().to_uppercase());
        let dotted = lad.path().join("x").join("..").join("Kaava").join(".");
        let slashed = PathBuf::from(real.to_string_lossy().replace('\\', "/") + "/");
        let verbatim = PathBuf::from(format!(r"\\?\{}", real.display()));
        let under = real.join("sub").join("deeper"); // not created: resolved all the same
        for p in [&real, &upper, &dotted, &slashed, &verbatim, &under] {
            let err = check_not_real_state_with(p, true, Some(lad.path().as_os_str())).expect_err(&p.display().to_string());
            assert!(err.to_string().contains("KAAVA_STATE_DIR"), "the refusal names the variable to set: {err}");
        }
    }

    /// A user who never ran Kaava has no `Kaava\` yet: nothing to canonicalize, so letter case is
    /// the comparison's own to ignore.
    #[test]
    fn the_real_folder_is_refused_in_any_case_even_before_it_exists() {
        let lad = tempfile::tempdir().unwrap();
        for p in [lad.path().join("KAAVA"), lad.path().join("kaava").join("state"), PathBuf::from(lad.path().to_string_lossy().to_uppercase()).join("Kaava")] {
            assert!(check_not_real_state_with(&p, true, Some(lad.path().as_os_str())).is_err(), "{}", p.display());
        }
    }

    #[test]
    fn a_scratch_folder_beside_it_is_allowed_and_so_is_anything_outside_a_test() {
        let lad = fake_local_app_data();
        let real = lad.path().join("Kaava");
        for p in [lad.path().join("Kaava-scratch"), lad.path().join("Kaav"), lad.path().join("other").join("Kaava"), lad.path().to_path_buf()] {
            assert!(check_not_real_state_with(&p, true, Some(lad.path().as_os_str())).is_ok(), "{}", p.display());
        }
        assert!(check_not_real_state_with(&real, false, Some(lad.path().as_os_str())).is_ok(), "the user's own supervisor uses it");
        assert!(check_not_real_state_with(&real, true, None).is_ok(), "no LOCALAPPDATA: no real folder to protect");
    }

    #[test]
    fn network_paths_are_refused_and_local_ones_are_not() {
        for p in [r"\\localhost\c$\Users\x\state", r"\\server\share\Kaava", r"\\?\UNC\server\share\Kaava"] {
            assert!(is_network_path(Path::new(p)), "{p}");
            let err = check_local(Path::new(p)).unwrap_err().to_string();
            assert!(err.contains("local disk"), "{err}");
        }
        let tmp = tempfile::tempdir().unwrap();
        for p in [tmp.path().to_path_buf(), PathBuf::from(format!(r"\\?\{}", tmp.path().display()))] {
            assert!(!is_network_path(&p), "{}", p.display());
            assert!(check_local(&p).is_ok());
        }
    }
}
