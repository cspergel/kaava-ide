//! OpenAI's Codex CLI, the second adapter (the adapters plan, Part C; AC §2.1). Built from Codex's
//! **public source and docs only**: openai/codex at `57b493a648aa44547f5debf6e3344fcd2b2af529`
//! (2026-11-27), cited per field in `tests/fixtures/codex/README.md`. The recording H-P1 (Task C0)
//! has not happened: every fact here is to be confirmed by it, and nothing that needs it is built.
//!
//! - [`adapter`]: Codex as an [`crate::agents::Adapter`], and its phase rule, read off the TUI's
//!   own title code (`tui/src/chatwidget/status_surfaces.rs`);
//! - [`rollout`]: a session's rollout file (`<home>\sessions\YYYY\MM\DD\rollout-<time>-<id>.jsonl`)
//!   and its first record, `session_meta`;
//! - [`link`]: the matcher, pure: new rollouts and a tab's spawn in, its link out (K1-K10);
//! - [`watch`]: the linker: its sessions' folder as [`crate::agents::new_sessions`] watches it;
//! - [`records`]: a rollout's lines as neutral events (`agents::record`);
//! - [`resume`]: the only builder of `resume <id>` and `fork <id>`, and the checks before;
//! - [`worktree`]: Codex's own isolation flag, not built yet (see there).
//!
//! **Its folder** ([`codex_home`]): `KAAVA_CODEX_HOME` in the supervisor's own environment (tests),
//! else `CODEX_HOME` from the tab's environment (when not empty: Codex treats an empty one as unset,
//! `utils/home-dir/src/lib.rs`), else `%USERPROFILE%\.codex`. A test is refused the user's real one
//! ([`crate::agents::guard_home`]). Kaava never writes in it.

pub mod adapter;
pub mod cards;
pub mod link;
pub mod records;
pub mod resume;
pub mod review;
pub mod rollout;
pub mod sent;
pub mod typed;
pub mod watch;
pub mod worktree;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use crate::environment::{self, EnvVars};

/// Codex's folder for a tab whose environment is `tab_env` (see the module docs); `None` if there
/// is none to read, or it is the user's real one in a test.
pub fn codex_home(tab_env: Option<&EnvVars>) -> Option<PathBuf> {
    let from_env = |name: &str| tab_env.and_then(|env| environment::get(env, name)).filter(|v| !v.is_empty()).map(PathBuf::from);
    let real = std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".codex"));
    let dir = std::env::var_os("KAAVA_CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| from_env("CODEX_HOME"))
        .or_else(|| from_env("USERPROFILE").map(|home| home.join(".codex")))
        .or_else(|| real.clone())?;
    super::guard_home(&dir, crate::state::guard::test_mode(), real.as_deref()).then_some(dir)
}

/// The npm package's launcher (`codex-cli/package.json`: `"bin": { "codex": "bin/codex.js" }`),
/// under a global `node_modules`.
const LAUNCHER: [&str; 4] = ["node_modules", "@openai", "codex", "bin"];

/// Finds Codex for a new tab from the PATH value `path_var` (`override_path`:
/// `KAAVA_CODEX_PATH`, used if it is an absolute path to a file). The program and its own
/// arguments, before any of the user's:
/// - a `codex.exe` on PATH (a native install) is started as it is;
/// - npm's `codex.cmd` shim is seen through to what it runs, `node <dir>\node_modules\@openai\codex\bin\codex.js`
///   (the shim's `node.exe` beside it first, else the PATH's), so no `cmd.exe` sits under ConPTY.
///   **Not the native `codex.exe` inside the package**: the launcher is what sets
///   `CODEX_MANAGED_PACKAGE_ROOT` and `CODEX_MANAGED_BY_NPM` for it (`codex-cli/bin/codex.js`), which
///   Codex reads for its install method (`codex-rs/install-context/src/lib.rs`); skipping it would
///   start a Codex that differs from the one typed in Windows Terminal. Verify with H-P1.
pub fn resolve_codex(path_var: &std::ffi::OsStr, override_path: Option<&Path>) -> Option<(PathBuf, Vec<String>)> {
    if let Some(p) = override_path.filter(|p| p.is_absolute() && p.is_file()) {
        return Some((p.to_path_buf(), Vec::new()));
    }
    for dir in std::env::split_paths(path_var).filter(|d| d.is_absolute()) {
        let direct = dir.join("codex.exe");
        if direct.is_file() {
            return Some((direct, Vec::new()));
        }
        if dir.join("codex.cmd").is_file() {
            let script = LAUNCHER.iter().fold(dir.clone(), |p, s| p.join(s)).join("codex.js");
            let node = Some(dir.join("node.exe")).filter(|n| n.is_file()).or_else(|| crate::programs::find_on_path(path_var, "node.exe"));
            if let (true, Some(node)) = (script.is_file(), node) {
                return Some((node, vec![script.to_string_lossy().into_owned()]));
            }
        }
    }
    None
}

/// [`resolve_codex`] for a tab whose fresh environment is `env`, `KAAVA_CODEX_PATH` read from it
/// first, then from the supervisor's own (`process_override`). A bad override falls through to
/// PATH, with a warning.
pub fn codex_program(env: &EnvVars, process_override: Option<OsString>) -> Result<(PathBuf, Vec<String>, Option<String>), String> {
    let non_empty = |v: &OsString| !v.is_empty();
    let over = environment::get(env, "KAAVA_CODEX_PATH").filter(non_empty).or(process_override.filter(non_empty)).map(PathBuf::from);
    let bad = over.as_deref().filter(|p| !(p.is_absolute() && p.is_file())).map(|p| format!("KAAVA_CODEX_PATH={} is not an absolute path to an existing file", p.display()));
    let path_var = environment::get(env, "PATH").unwrap_or_default();
    match (resolve_codex(&path_var, over.as_deref()), bad) {
        (Some((exe, args)), bad) => Ok((exe.clone(), args, bad.map(|b| format!("{b}; using {} from PATH instead", exe.display())))),
        (None, Some(bad)) => Err(format!("Codex CLI not found: {bad}, and there is no codex on PATH")),
        (None, None) => Err("Codex CLI not found on PATH (set KAAVA_CODEX_PATH to codex.exe)".to_string()),
    }
}

/// A folder as the matcher compares it: `\\?\` dropped, `/` as `\`, no trailing separator,
/// lowercase (Windows folders are named without case). How Codex writes `cwd` on Windows (as
/// typed, or canonical) is a recording question: verify with H-P1.
pub fn fold_dir(p: &str) -> String {
    let p = p.strip_prefix(r"\\?\").unwrap_or(p).replace('/', "\\");
    p.trim_end_matches('\\').to_lowercase()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }

    #[test]
    fn a_test_never_reads_the_real_codex_folder() {
        let real = Path::new(r"C:\Users\someone\.codex");
        for p in [r"C:\Users\someone\.codex", r"C:\USERS\SOMEONE\.CODEX\", r"C:\Users\someone\.codex\sessions\2026"] {
            assert!(!super::super::guard_home(Path::new(p), true, Some(real)), "{p}");
        }
        assert!(super::super::guard_home(Path::new(r"C:\scratch\codex"), true, Some(real)));
        assert!(super::super::guard_home(Path::new(r"C:\Users\someone\.codex-scratch"), true, Some(real)), "a sibling is not the real one");
    }

    #[test]
    fn the_tabs_codex_home_comes_before_its_profile_folder_and_an_empty_one_is_unset() {
        if std::env::var_os("KAAVA_CODEX_HOME").is_some() {
            return;
        }
        let env = |pairs: &[(&str, &str)]| -> EnvVars { pairs.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
        assert_eq!(codex_home(Some(&env(&[("USERPROFILE", r"C:\scratch\home"), ("codex_home", r"C:\scratch\cx")]))), Some(PathBuf::from(r"C:\scratch\cx")));
        assert_eq!(codex_home(Some(&env(&[("USERPROFILE", r"C:\scratch\home"), ("CODEX_HOME", "")]))), Some(PathBuf::from(r"C:\scratch\home\.codex")), "empty is unset");
        assert_eq!(codex_home(Some(&env(&[("USERPROFILE", r"C:\scratch\home")]))), Some(PathBuf::from(r"C:\scratch\home\.codex")));
    }

    /// npm's shim is seen through to its own launcher run by node (never `cmd.exe`, never the
    /// package's inner exe); a native `codex.exe` is used as found; a shim without its launcher,
    /// or with no node, is no Codex.
    #[test]
    fn the_npm_shim_resolves_to_its_node_launcher_and_a_native_exe_as_found() {
        let npm = tempfile::tempdir().unwrap();
        let path = std::env::join_paths([npm.path()]).unwrap();
        touch(&npm.path().join("codex.cmd"));
        assert_eq!(resolve_codex(&path, None), None, "a shim alone");
        let script = npm.path().join(r"node_modules\@openai\codex\bin\codex.js");
        touch(&script);
        // The inner exe is there too: still the launcher.
        touch(&npm.path().join(r"node_modules\@openai\codex\node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc\bin\codex.exe"));
        let no_node_path = std::env::join_paths([npm.path()]).unwrap();
        assert_eq!(resolve_codex(&no_node_path, None), None, "no node beside it or on PATH");
        touch(&npm.path().join("node.exe"));
        assert_eq!(resolve_codex(&path, None), Some((npm.path().join("node.exe"), vec![script.to_string_lossy().into_owned()])));
        let native = tempfile::tempdir().unwrap();
        touch(&native.path().join("codex.exe"));
        let both = std::env::join_paths([native.path(), npm.path()]).unwrap();
        assert_eq!(resolve_codex(&both, None), Some((native.path().join("codex.exe"), vec![])), "the earlier PATH entry wins");
        let over = native.path().join("codex.exe");
        assert_eq!(resolve_codex(&path, Some(&over)), Some((over.clone(), vec![])), "KAAVA_CODEX_PATH");
        assert_eq!(resolve_codex(&path, Some(Path::new("codex.exe"))).map(|r| r.0), Some(npm.path().join("node.exe")), "a relative override is not used");
    }

    #[test]
    fn folders_compare_without_case_prefix_or_trailing_separator() {
        assert_eq!(fold_dir(r"\\?\C:\Work\Shop\"), fold_dir("c:/work/shop"));
        assert_ne!(fold_dir(r"C:\Work\Shop"), fold_dir(r"C:\Work\Shop2"));
    }
}
