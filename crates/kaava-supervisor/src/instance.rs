//! One supervisor per state directory.
//!
//! The endpoint file alone cannot guarantee that: two supervisors starting at the same moment both
//! find no live endpoint, and the second to write its file orphans the first (it runs on, with
//! sessions nobody can reach). So `run` first takes this lock, a named mutex object derived from
//! the state directory. It exists while its holder lives and is released by Windows however that
//! process ends, so a crashed supervisor never leaves it stuck.
//!
//! Scope: the object lives in the `Local\` namespace, so the lock is per logon session (a second
//! Windows session of the same user is not excluded).

use std::{
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{FromRawHandle, OwnedHandle},
    },
    path::Path,
};

use windows_sys::Win32::{Foundation::ERROR_ALREADY_EXISTS, System::Threading::CreateMutexW};

/// Held for as long as this process is the state directory's supervisor.
#[derive(Debug)]
pub struct InstanceLock {
    _handle: OwnedHandle,
}

/// The lock's object name: the same for every spelling of the same directory (`canonicalize`
/// resolves `.`/`..`, links, and letter case to the directory's real path). Hashed, because a name
/// may not contain `\` and is limited in length; FNV-1a, because the name must stay the same
/// across Rust versions (supervisors built by different toolchains must exclude each other).
fn lock_name(state_dir: &Path) -> io::Result<Vec<u16>> {
    let canonical = std::fs::canonicalize(state_dir)?;
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in canonical.to_string_lossy().bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Ok(std::ffi::OsStr::new(&format!("Local\\kaava-supervisor-{hash:016x}")).encode_wide().chain([0]).collect())
}

impl InstanceLock {
    /// `Some` if this process now holds the lock for `state_dir` (which must exist); `None` if
    /// another process holds it.
    pub fn try_acquire(state_dir: &Path) -> io::Result<Option<Self>> {
        let name = lock_name(state_dir)?;
        // SAFETY: `name` is NUL-terminated. Default security attributes: the handle is not
        // inheritable, so no session program can keep the object (and the lock) alive.
        let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let err = io::Error::last_os_error();
        if raw.is_null() {
            return Err(err);
        }
        // SAFETY: CreateMutexW returned a handle we now own.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        if err.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
            return Ok(None); // dropping our handle leaves the holder's object untouched
        }
        Ok(Some(Self { _handle: handle }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_acquire_fails_until_the_first_is_released() {
        let dir = tempfile::tempdir().unwrap();
        let first = InstanceLock::try_acquire(dir.path()).unwrap();
        assert!(first.is_some());
        assert!(InstanceLock::try_acquire(dir.path()).unwrap().is_none(), "lock must be exclusive");
        drop(first);
        assert!(InstanceLock::try_acquire(dir.path()).unwrap().is_some(), "released lock must be free again");
    }

    #[test]
    fn different_directories_do_not_exclude_each_other() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let _a = InstanceLock::try_acquire(a.path()).unwrap().unwrap();
        assert!(InstanceLock::try_acquire(b.path()).unwrap().is_some());
    }

    #[test]
    fn another_spelling_of_the_same_directory_is_the_same_lock() {
        let dir = tempfile::tempdir().unwrap();
        let _held = InstanceLock::try_acquire(dir.path()).unwrap().unwrap();
        let upper = std::path::PathBuf::from(dir.path().to_string_lossy().to_uppercase());
        let dotted = dir.path().join(".");
        assert!(InstanceLock::try_acquire(&upper).unwrap().is_none(), "case must not matter");
        assert!(InstanceLock::try_acquire(&dotted).unwrap().is_none(), "path form must not matter");
    }

    #[test]
    fn missing_directory_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(InstanceLock::try_acquire(&dir.path().join("nope")).is_err());
    }
}
