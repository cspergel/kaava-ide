//! Process-wide DLL search hardening.

use std::sync::OnceLock;

/// Restricts this process's default DLL search to the application directory and System32, so a
/// DLL loaded by bare name can never come from PATH or the current directory.
///
/// Why: portable-pty 0.9 checks that kernel32 has ConPTY and then still calls
/// `LoadLibrary("conpty.dll")`, preferring whatever that finds — and the standard search order
/// includes every PATH directory. With WezTerm on PATH, every session silently ran under WezTerm's
/// conpty.dll and OpenConsole.exe; any writable PATH directory could hijack every session (DLL
/// planting), and behavior depended on what else happened to be installed.
///
/// After this, sessions use the inbox ConPTY in kernel32 (hosted by System32's conhost.exe), unless
/// Kaava deliberately ships a `conpty.dll` (with its OpenConsole.exe) next to `kaava-supervisor.exe`,
/// as Windows Terminal does. Libraries the supervisor links against are resolved at process start
/// and unaffected; anything it loads at run time by bare name must live in System32 or the
/// application directory (userenv.dll, used by `environment::user_environment`, is in System32).
///
/// Must run before portable-pty first loads ConPTY: it keeps the first module it got for the life
/// of the process. `pty::spawn` calls this first; `main` calls it before anything else. Idempotent:
/// only the first call does anything, and every call returns its outcome.
pub fn harden_dll_search() -> std::io::Result<()> {
    static OUTCOME: OnceLock<Option<i32>> = OnceLock::new();
    let failed = *OUTCOME.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{
            LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
        };
        // SAFETY: takes only flags; affects later LoadLibrary calls in this process.
        let ok = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
        (ok == 0).then(|| std::io::Error::last_os_error().raw_os_error().unwrap_or(0))
    });
    match failed {
        None => Ok(()),
        Some(code) => Err(std::io::Error::from_raw_os_error(code)),
    }
}
