use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use kaava_ipc::Program;

use crate::{environment, pty::SpawnSpec};

pub fn find_on_path(path_var: &OsStr, file: &str) -> Option<PathBuf> {
    std::env::split_paths(path_var).map(|d| d.join(file)).find(|p| p.is_file())
}

/// Finds the native Claude Code executable. npm installs Claude Code as `claude.cmd` wrapping
/// `node_modules\@anthropic-ai\claude-code\bin\claude.exe`; launching through the `.cmd` would
/// put `cmd.exe` between ConPTY and Claude (Ctrl+C → "Terminate batch job (Y/N)?"), so the
/// wrapped exe is returned instead.
pub fn resolve_claude(path_var: &OsStr, override_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = override_path.filter(|p| p.is_file()) {
        return Some(p.to_path_buf());
    }
    for dir in std::env::split_paths(path_var) {
        let direct = dir.join("claude.exe");
        if direct.is_file() {
            return Some(direct);
        }
        if dir.join("claude.cmd").is_file() {
            let wrapped = dir
                .join("node_modules")
                .join("@anthropic-ai")
                .join("claude-code")
                .join("bin")
                .join("claude.exe");
            if wrapped.is_file() {
                return Some(wrapped);
            }
        }
    }
    None
}

pub fn spawn_spec(program: Program, cwd: Option<String>, cols: u16, rows: u16) -> Result<SpawnSpec, String> {
    // Fresh from the user's profile, so programs are resolved against the *current* PATH.
    let env = environment::user_environment().map_err(|e| format!("cannot build session environment: {e}"))?;
    let cwd = match cwd.filter(|c| !c.trim().is_empty()) {
        Some(c) => {
            let p = PathBuf::from(c.trim());
            if !p.is_dir() {
                return Err(format!("working directory does not exist: {c}"));
            }
            p
        }
        None => environment::get(&env, "USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")),
    };
    let path_var = environment::get(&env, "PATH").unwrap_or_default();
    let (exe, args) = match program {
        Program::Shell => (
            find_on_path(&path_var, "pwsh.exe").unwrap_or_else(|| PathBuf::from("powershell.exe")),
            vec!["-NoLogo".to_string()],
        ),
        Program::Claude => {
            let override_path = std::env::var_os("KAAVA_CLAUDE_PATH").map(PathBuf::from);
            let exe = resolve_claude(&path_var, override_path.as_deref()).ok_or_else(|| {
                "Claude Code CLI not found on PATH (set KAAVA_CLAUDE_PATH to claude.exe)".to_string()
            })?;
            (exe, Vec::new())
        }
    };
    Ok(SpawnSpec { program: exe, args, cwd, cols, rows, env: Some(env) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, fs};

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }

    fn native_under(dir: &Path) -> PathBuf {
        dir.join("node_modules").join("@anthropic-ai").join("claude-code").join("bin").join("claude.exe")
    }

    fn path_of(dirs: &[&Path]) -> OsString {
        std::env::join_paths(dirs).unwrap()
    }

    #[test]
    fn npm_shim_resolves_to_the_native_exe_it_wraps() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.cmd"));
        touch(&native_under(npm.path()));
        assert_eq!(resolve_claude(&path_of(&[npm.path()]), None), Some(native_under(npm.path())));
    }

    #[test]
    fn shim_without_native_exe_is_not_a_match() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.cmd"));
        assert_eq!(resolve_claude(&path_of(&[npm.path()]), None), None);
    }

    #[test]
    fn earlier_path_entry_wins() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        touch(&first.path().join("claude.exe"));
        touch(&second.path().join("claude.cmd"));
        touch(&native_under(second.path()));
        let got = resolve_claude(&path_of(&[first.path(), second.path()]), None);
        assert_eq!(got, Some(first.path().join("claude.exe")));
    }

    #[test]
    fn existing_override_wins_and_missing_override_falls_back() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.exe"));
        let custom = tempfile::tempdir().unwrap();
        let custom_exe = custom.path().join("my-claude.exe");
        touch(&custom_exe);
        let path = path_of(&[npm.path()]);
        assert_eq!(resolve_claude(&path, Some(&custom_exe)), Some(custom_exe.clone()));
        let missing = custom.path().join("nope.exe");
        assert_eq!(resolve_claude(&path, Some(&missing)), Some(npm.path().join("claude.exe")));
    }

    #[test]
    fn spawn_spec_rejects_missing_working_directory() {
        let err = spawn_spec(Program::Shell, Some(r"C:\no\such\dir\kaava".into()), 80, 24).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn spawn_spec_uses_given_directory_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let spec = spawn_spec(Program::Shell, Some(dir.path().display().to_string()), 132, 41).unwrap();
        assert_eq!((spec.cwd.as_path(), spec.cols, spec.rows), (dir.path(), 132, 41));
    }

    #[test]
    fn spawn_spec_uses_fresh_profile_environment() {
        let spec = spawn_spec(Program::Shell, None, 80, 24).unwrap();
        let env = spec.env.expect("sessions must get an explicit environment");
        assert_eq!(crate::environment::get(&env, "CARGO_MANIFEST_DIR"), None);
        assert_eq!(spec.cwd, PathBuf::from(std::env::var_os("USERPROFILE").unwrap()), "blank cwd = home");
    }
}
