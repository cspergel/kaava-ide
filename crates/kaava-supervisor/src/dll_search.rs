//! Process-wide DLL loading: the search hardening, and the bundled ConPTY.

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// Restricts this process's default DLL search to System32, so a DLL loaded by bare name can never
/// come from PATH, the current directory, or the supervisor's own directory.
///
/// Why: a ConPTY loaded by bare name (`LoadLibrary("conpty.dll")`, as portable-pty 0.9 did before
/// Kaava created its own pseudoconsoles) goes through the standard search order, which includes
/// every PATH directory. With WezTerm on PATH, every session silently ran under WezTerm's
/// conpty.dll and OpenConsole.exe; any writable PATH directory could hijack every session (DLL
/// planting), and behavior depended on what else happened to be installed.
///
/// Kaava ships its own `conpty.dll` and `OpenConsole.exe` next to `kaava-supervisor.exe`, as
/// Windows Terminal does (vendor/conpty, see [`load_conpty`]), loads that by full path, and takes
/// its functions from that module (`conpty.rs`). Without them, sessions use the inbox ConPTY in
/// kernel32 (hosted by System32's conhost.exe), never anything on PATH. The application directory
/// is not searched either: a `conpty.dll` there without its `OpenConsole.exe` is no bundle
/// ([`load_conpty`] reports the inbox conhost), and nothing may load it by name (it would start the
/// inbox conhost itself, through a module nobody chose). Libraries the supervisor links against
/// are resolved at process start and unaffected; anything it loads at run time by bare name must
/// live in System32 (userenv.dll, used by `environment::user_environment`, does).
///
/// [`load_conpty`] calls this first; `main` calls it before anything else.
/// Idempotent: only the first call does anything, and every call returns its outcome.
pub fn harden_dll_search() -> std::io::Result<()> {
    static OUTCOME: OnceLock<Option<i32>> = OnceLock::new();
    let failed = *OUTCOME.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
        // SAFETY: takes only flags; affects later LoadLibrary calls in this process.
        let ok = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
        (ok == 0).then(|| std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    });
    match failed {
        None => Ok(()),
        Some(code) => Err(std::io::Error::from_raw_os_error(code)),
    }
}

/// The console host every session of this process runs under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsoleHost {
    /// The bundled `conpty.dll` was loaded from this directory; it starts the `OpenConsole.exe`
    /// next to it for each session.
    Bundled(PathBuf),
    /// The inbox ConPTY in kernel32 (System32's conhost.exe), and why.
    Inbox(String),
}

/// The directory [`load_conpty`] loads from, once chosen.
static CONPTY_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Chooses the directory the bundled ConPTY is loaded from, instead of this executable's own.
/// For tests, whose binaries cargo builds into directories of their own (`build/<pkg>/<hash>/out`),
/// where nothing can put the bundle: they load it from the vendor directory. False if the
/// directory was already chosen (by an earlier call, or by the first session).
pub fn use_conpty_from(dir: impl Into<PathBuf>) -> bool {
    CONPTY_DIR.set(dir.into()).is_ok()
}

/// Where the bundle is looked for when [`use_conpty_from`] was not called: next to this
/// executable, as installed and as built (`crates/kaava-supervisor/build.rs`). The crate's own
/// unit tests use the vendor directory (see `use_conpty_from`).
fn default_conpty_dir() -> PathBuf {
    if cfg!(test) {
        return PathBuf::from(env!("KAAVA_CONPTY_VENDOR_DIR"));
    }
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// Hardens DLL search ([`harden_dll_search`]), then loads the bundled `conpty.dll` by its full
/// path ([`bundled_conpty_module`]), so nothing is searched for. Only if `OpenConsole.exe` sits
/// beside it: conpty.dll would otherwise fall back to the inbox conhost without a word
/// (microsoft/terminal `winconpty.cpp`), and the outcome reported here would be wrong. Runs once
/// per process; every call returns the same outcome.
pub fn load_conpty() -> std::io::Result<&'static ConsoleHost> {
    harden_dll_search()?;
    static HOST: OnceLock<ConsoleHost> = OnceLock::new();
    Ok(HOST.get_or_init(|| {
        let dir = CONPTY_DIR.get_or_init(default_conpty_dir);
        match bundle_in(dir) {
            Ok(dll) => match load_library(&dll) {
                Ok(()) => ConsoleHost::Bundled(dir.clone()),
                Err(e) => ConsoleHost::Inbox(format!("loading {} failed: {e}", dll.display())),
            },
            Err(why) => ConsoleHost::Inbox(why),
        }
    }))
}

/// The `conpty.dll` to load from `dir`, if the bundle there is whole: without `OpenConsole.exe`
/// beside it, conpty.dll would quietly use the inbox conhost instead.
fn bundle_in(dir: &Path) -> Result<PathBuf, String> {
    let (dll, host) = (dir.join("conpty.dll"), dir.join("OpenConsole.exe"));
    match (dll.is_file(), host.is_file()) {
        (true, true) => Ok(dll),
        (true, false) => Err(format!("conpty.dll without OpenConsole.exe in {}", dir.display())),
        _ => Err(format!("no conpty.dll in {}", dir.display())),
    }
}

/// The module [`load_conpty`] loaded, if it chose the bundle.
static MODULE: OnceLock<usize> = OnceLock::new();

/// The bundled `conpty.dll`, once [`load_conpty`] has loaded it; it stays loaded for good.
pub fn bundled_conpty_module() -> Option<windows_sys::Win32::Foundation::HMODULE> {
    MODULE.get().map(|&m| m as windows_sys::Win32::Foundation::HMODULE)
}

/// Loads `path` (a full path, so no search happens) and keeps it loaded for good.
fn load_library(path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated path; the module is never freed (sessions use it for the life of
    // the process).
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0) };
    if module.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let _ = MODULE.set(module as usize);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_is_used_only_when_both_files_are_there() {
        let dir = tempfile::tempdir().unwrap();
        assert!(bundle_in(dir.path()).unwrap_err().contains("no conpty.dll"));
        std::fs::write(dir.path().join("conpty.dll"), b"x").unwrap();
        assert!(bundle_in(dir.path()).unwrap_err().contains("without OpenConsole.exe"));
        std::fs::write(dir.path().join("OpenConsole.exe"), b"x").unwrap();
        assert_eq!(bundle_in(dir.path()), Ok(dir.path().join("conpty.dll")));
        // A directory of that name is not the file.
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(other.path().join("conpty.dll")).unwrap();
        std::fs::write(other.path().join("OpenConsole.exe"), b"x").unwrap();
        assert!(bundle_in(other.path()).is_err());
    }

    #[test]
    fn the_crates_own_tests_load_the_vendored_bundle() {
        assert_eq!(bundle_in(&default_conpty_dir()), Ok(PathBuf::from(env!("KAAVA_CONPTY_VENDOR_DIR")).join("conpty.dll")));
    }
}

