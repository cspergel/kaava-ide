use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use kaava_ipc::Program;

use crate::{
    environment::{self, EnvVars},
    pty::SpawnSpec,
};

/// The absolute directories of a PATH value. `split_paths` yields `""` for `;;` or a trailing
/// `;`, and entries like `bin` are relative; probing those would search the supervisor's cwd and
/// could hand back a relative program path, so both are skipped.
fn absolute_dirs(path_var: &OsStr) -> impl Iterator<Item = PathBuf> + '_ {
    std::env::split_paths(path_var).filter(|d| d.is_absolute())
}

pub fn find_on_path(path_var: &OsStr, file: &str) -> Option<PathBuf> {
    absolute_dirs(path_var).map(|d| d.join(file)).find(|p| p.is_file())
}

/// Finds the native Claude Code executable. npm installs Claude Code as `claude.cmd` wrapping
/// `node_modules\@anthropic-ai\claude-code\bin\claude.exe`; launching through the `.cmd` would
/// put `cmd.exe` between ConPTY and Claude (Ctrl+C → "Terminate batch job (Y/N)?"), so the
/// wrapped exe is returned instead. An override is used only if it is an absolute path to a file.
pub fn resolve_claude(path_var: &OsStr, override_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = override_path.filter(|p| usable_override(p)) {
        return Some(p.to_path_buf());
    }
    for dir in absolute_dirs(path_var) {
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

fn usable_override(p: &Path) -> bool {
    p.is_absolute() && p.is_file()
}

/// An absolute path from `name` in the session environment, if it holds one.
fn absolute_var(env: &EnvVars, name: &str) -> Option<PathBuf> {
    environment::get(env, name).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// PowerShell 7 (`pwsh.exe`) if it is on the session PATH, else Windows PowerShell from the PATH,
/// else Windows PowerShell at its fixed location under `SystemRoot`. Always an absolute path.
fn shell_program(env: &EnvVars) -> (PathBuf, Vec<String>) {
    let path_var = environment::get(env, "PATH").unwrap_or_default();
    let exe = find_on_path(&path_var, "pwsh.exe")
        .or_else(|| find_on_path(&path_var, "powershell.exe"))
        .unwrap_or_else(|| {
            absolute_var(env, "SystemRoot")
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
        });
    (exe, vec!["-NoLogo".to_string()])
}

/// The desktop's prompt hook for PowerShell, shipped beside this program (kaava-native's
/// `profiles::HOOK_FILE`): a shell started from a phone gets it as the desktop's own tabs do.
pub const SHELL_HOOK: &str = "kaava-shell-integration.ps1";

/// Gives `spec`, an interactive PowerShell, the prompt hook, if it is there.
pub fn hook_shell(spec: &mut SpawnSpec) {
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join(SHELL_HOOK)));
    if let Some(p) = beside.filter(|p| p.is_file()) {
        spec.args.extend(hook_args(&p));
    }
}

/// As kaava-native's `profiles::hook_args`: read as text, so that neither the execution policy nor a
/// download's mark stops it; every character PowerShell takes as a single quote is doubled.
fn hook_args(path: &Path) -> [String; 3] {
    let mut p = String::new();
    for c in path.to_string_lossy().chars() {
        p.push(c);
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}') {
            p.push(c);
        }
    }
    ["-NoExit".into(), "-Command".into(), format!(". ([scriptblock]::Create([IO.File]::ReadAllText('{p}')))")]
}

/// Resolves Claude Code for a session. `KAAVA_CLAUDE_PATH` is read from the fresh session
/// environment first (so a user variable set after the supervisor started applies to the next
/// tab), then from the supervisor's own environment (`process_override`). An override that is not
/// an absolute path to a file falls through to PATH, and the returned warning says so. Claude's
/// adapter's `resolve` (`agents::claude::adapter`).
pub(crate) fn claude_program(
    env: &EnvVars,
    process_override: Option<OsString>,
) -> Result<(PathBuf, Option<String>), String> {
    let non_empty = |v: &OsString| !v.is_empty();
    let override_path = environment::get(env, "KAAVA_CLAUDE_PATH")
        .filter(non_empty)
        .or(process_override.filter(non_empty))
        .map(PathBuf::from);
    let bad_override = override_path.as_deref().filter(|p| !usable_override(p)).map(|p| {
        format!("KAAVA_CLAUDE_PATH={} is not an absolute path to an existing file", p.display())
    });
    let path_var = environment::get(env, "PATH").unwrap_or_default();
    match (resolve_claude(&path_var, override_path.as_deref()), bad_override) {
        (Some(exe), bad) => {
            let warning = bad.map(|b| format!("{b}; using {} from PATH instead", exe.display()));
            Ok((exe, warning))
        }
        (None, Some(bad)) => Err(format!("Claude Code CLI not found: {bad}, and there is no claude.exe on PATH")),
        (None, None) => Err("Claude Code CLI not found on PATH (set KAAVA_CLAUDE_PATH to claude.exe)".to_string()),
    }
}

pub fn spawn_spec(program: Program, cwd: Option<String>, cols: u16, rows: u16) -> Result<SpawnSpec, String> {
    spawn_spec_profiled(program, cwd, cols, rows, None, &environment::NoSecrets).map(|(spec, _)| spec)
}

/// [`spawn_spec`] with a launch profile (the adapters plan, Task B1): the same program, resolved
/// from the user's own environment (a profile changes the environment only, never which program
/// starts or its arguments), in the user's environment with the profile applied
/// ([`environment::apply`]). Also the keys the tab holds, for the redactor while it runs. With no
/// profile it is exactly [`spawn_spec`]'s (P2, E14).
pub fn spawn_spec_profiled(
    program: Program,
    cwd: Option<String>,
    cols: u16,
    rows: u16,
    profile: Option<&kaava_ipc::Profile>,
    secrets: &dyn environment::Unseal,
) -> Result<(SpawnSpec, Vec<environment::SecretValue>), String> {
    let mut spec = user_spawn_spec(program, cwd, cols, rows)?;
    let user = spec.env.take().unwrap_or_default();
    match environment::apply(user, profile, secrets) {
        Ok(applied) => {
            spec.env = Some(applied.env);
            Ok((spec, applied.secrets))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// A shell profile's program, found for a tab (`kaava_ipc::shell`; approved 2026-11-29): the
/// command's own checks, then an absolute path that must be a file, or a bare name looked for on
/// the tab's PATH (with no extension, as `.exe`, then `.com`). Only a program (`.exe`, `.com`): a
/// batch file runs through `cmd.exe`, which parses its arguments again, so it is refused (`cmd.exe
/// /c` it instead). **Never Claude Code**: a program named `claude` is refused, since a Claude tab
/// starts by its own path (`program: claude`), exactly as typed, and nothing else may start it.
pub fn resolve_command(env: &EnvVars, c: &kaava_ipc::ShellCommand) -> Result<PathBuf, String> {
    kaava_ipc::shell::check(c).map_err(|r| r.to_string())?;
    let exe = if kaava_ipc::shell::is_absolute(&c.exe) {
        let p = PathBuf::from(&c.exe);
        if !p.is_file() {
            return Err(format!("{} is not a file", c.exe));
        }
        p
    } else {
        let path_var = environment::get(env, "PATH").unwrap_or_default();
        let names = if Path::new(&c.exe).extension().is_some() { vec![c.exe.clone()] } else { vec![format!("{}.exe", c.exe), format!("{}.com", c.exe)] };
        names.iter().find_map(|n| find_on_path(&path_var, n)).ok_or_else(|| format!("{} is not found on PATH", c.exe))?
    };
    let lower = |s: Option<&OsStr>| s.map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if lower(exe.file_stem()) == "claude" {
        return Err("Claude Code starts as a Claude tab, never as a shell command".into());
    }
    match lower(exe.extension()).as_str() {
        "exe" | "com" => Ok(exe),
        "bat" | "cmd" => Err(format!("{} is a batch file, which cmd.exe parses again: run it with cmd.exe /c instead", c.exe)),
        _ => Err(format!("{} is not a program (.exe)", c.exe)),
    }
}

/// A shell tab that runs `command` (`kaava_ipc::shell`): exactly a shell tab's spec (the user's
/// environment with the profile applied, in `cwd`), then its program found in that environment
/// ([`resolve_command`]) and its arguments as given, one each: ConPTY's command line quotes each as
/// the MSVC runtime parses it, and nothing joins or splits them.
pub fn command_spec_profiled(
    command: &kaava_ipc::ShellCommand,
    cwd: Option<String>,
    cols: u16,
    rows: u16,
    profile: Option<&kaava_ipc::Profile>,
    secrets: &dyn environment::Unseal,
) -> Result<(SpawnSpec, Vec<environment::SecretValue>), String> {
    kaava_ipc::shell::check(command).map_err(|r| r.to_string())?;
    let (mut spec, keys) = spawn_spec_profiled(Program::Shell, cwd, cols, rows, profile, secrets)?;
    let empty = EnvVars::new();
    spec.program = resolve_command(spec.env.as_ref().unwrap_or(&empty), command)?;
    spec.args = command.args.clone();
    Ok((spec, keys))
}

/// An ACP agent's environment and folder (the ACP plan, AX6: its pipes spawn, beside ConPTY's): the
/// user's fresh environment with the tab's launch profile applied, exactly as a tab's, and the
/// folder checked (absolute, a folder that exists). The agent's program is then found in this
/// environment (`agents::acp::known`), and its arguments built only by `agents::acp::launch`.
pub fn acp_environment(cwd: &str, profile: Option<&kaava_ipc::Profile>, secrets: &dyn environment::Unseal) -> Result<(PathBuf, EnvVars, Vec<environment::SecretValue>), String> {
    let p = PathBuf::from(cwd.trim());
    if cwd.trim().is_empty() || !p.is_absolute() {
        return Err(format!("the folder must be an absolute path: {cwd}"));
    }
    if !p.is_dir() {
        return Err(format!("the folder does not exist: {cwd}"));
    }
    let user = environment::user_environment().map_err(|e| format!("cannot build the agent's environment: {e}"))?;
    let applied = environment::apply(user, profile, secrets).map_err(|e| e.to_string())?;
    Ok((p, applied.env, applied.secrets))
}

/// What a shell tab that runs `exe` is called: its file name without the extension (`cmd`, `wsl`).
pub fn command_label(exe: &Path) -> String {
    exe.file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Shell".into())
}

/// [`spawn_spec_profiled`] for a tab of `agent` (the adapters plan, §4 `spawn_agent`): the program
/// its adapter resolves from the user's own environment, no argument, then the profile applied,
/// exactly as for Claude.
pub fn agent_spec_profiled(
    agent: &dyn crate::agents::Adapter,
    cwd: Option<String>,
    cols: u16,
    rows: u16,
    profile: Option<&kaava_ipc::Profile>,
    secrets: &dyn environment::Unseal,
) -> Result<(SpawnSpec, Vec<environment::SecretValue>), String> {
    let mut spec = user_spawn_spec_as(Some(agent), cwd, cols, rows)?;
    let user = spec.env.take().unwrap_or_default();
    match environment::apply(user, profile, secrets) {
        Ok(applied) => {
            spec.env = Some(applied.env);
            Ok((spec, applied.secrets))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// [`resume_spec_profiled`] for a tab of `agent`: its new tab's spec, in `cwd`, with `args` (built
/// only by that adapter's own resume module).
pub fn agent_resume_spec_profiled(
    agent: &dyn crate::agents::Adapter,
    cwd: String,
    cols: u16,
    rows: u16,
    args: Vec<String>,
    profile: Option<&kaava_ipc::Profile>,
    secrets: &dyn environment::Unseal,
) -> Result<(SpawnSpec, Vec<environment::SecretValue>), String> {
    let (mut spec, keys) = agent_spec_profiled(agent, Some(cwd), cols, rows, profile, secrets)?;
    // After the launch's own (npm's Codex is `node codex.js`: without its script nothing would start).
    spec.args.extend(args);
    Ok((spec, keys))
}

fn user_spawn_spec(program: Program, cwd: Option<String>, cols: u16, rows: u16) -> Result<SpawnSpec, String> {
    user_spawn_spec_as(crate::agents::for_program(program), cwd, cols, rows)
}

fn user_spawn_spec_as(agent: Option<&dyn crate::agents::Adapter>, cwd: Option<String>, cols: u16, rows: u16) -> Result<SpawnSpec, String> {
    // Fresh from the user's profile, so programs are resolved against the *current* PATH.
    let env = environment::user_environment().map_err(|e| format!("cannot build session environment: {e}"))?;
    let cwd = match cwd.filter(|c| !c.trim().is_empty()) {
        Some(c) => {
            let p = PathBuf::from(c.trim());
            if !p.is_absolute() {
                return Err(format!("working directory must be an absolute path: {c}"));
            }
            if !p.is_dir() {
                return Err(format!("working directory does not exist: {c}"));
            }
            p
        }
        None => absolute_var(&env, "USERPROFILE")
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| p.is_absolute()))
            .ok_or_else(|| "no working directory given and USERPROFILE is not set".to_string())?,
    };
    // An agent's tab starts what its adapter resolves (no arguments); anything else is a shell.
    let (exe, args) = match agent {
        None => shell_program(&env),
        Some(agent) => {
            let launch = agent.resolve(&env)?;
            if let Some(w) = launch.warning {
                eprintln!("kaava-supervisor: warning: {w}");
            }
            (launch.exe, launch.args)
        }
    };
    Ok(SpawnSpec { program: exe, args, cwd, cols, rows, env: Some(env), restored: None })
}

/// A Claude tab resumed (Phase 1 plan, Task 11): exactly what [`spawn_spec`] gives a new Claude
/// tab (the user's own environment, Claude's path), in `cwd` as given, with `args` (built only by
/// `agents::claude::resume::args`).
pub fn resume_spec(cwd: String, cols: u16, rows: u16, args: Vec<String>) -> Result<SpawnSpec, String> {
    resume_spec_profiled(cwd, cols, rows, args, None, &environment::NoSecrets).map(|(spec, _)| spec)
}

/// [`resume_spec`] with the old tab's profile (AP7: Resume and Fork reuse it).
pub fn resume_spec_profiled(
    cwd: String,
    cols: u16,
    rows: u16,
    args: Vec<String>,
    profile: Option<&kaava_ipc::Profile>,
    secrets: &dyn environment::Unseal,
) -> Result<(SpawnSpec, Vec<environment::SecretValue>), String> {
    let (mut spec, keys) = spawn_spec_profiled(Program::Claude, Some(cwd), cols, rows, profile, secrets)?;
    spec.args = args;
    Ok((spec, keys))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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

    fn env_of(pairs: &[(&str, &OsStr)]) -> EnvVars {
        pairs.iter().map(|(k, v)| (OsString::from(k), v.to_os_string())).collect()
    }

    /// A directory under cargo's test cwd (the crate dir), named by a *relative* path.
    fn relative_tempdir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::Builder::new().prefix(".kaava-rel-").tempdir_in(".").unwrap();
        let rel = PathBuf::from(dir.path().file_name().unwrap());
        assert!(rel.is_relative() && rel.is_dir());
        (dir, rel)
    }

    // ---- find_on_path ----

    #[test]
    fn a_hooked_shell_reads_the_hook_as_text_whatever_its_folder_is_called() {
        let a = hook_args(Path::new("C:\\O\u{2019}B'n\\h.ps1"));
        assert_eq!((a[0].as_str(), a[1].as_str()), ("-NoExit", "-Command"));
        assert_eq!(a[2], ". ([scriptblock]::Create([IO.File]::ReadAllText('C:\\O\u{2019}\u{2019}B''n\\h.ps1')))");
    }

    #[test]
    fn find_on_path_returns_first_matching_file() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        touch(&b.path().join("tool.exe"));
        fs::create_dir(a.path().join("tool.exe")).unwrap(); // a directory is not a match
        assert_eq!(find_on_path(&path_of(&[a.path(), b.path()]), "tool.exe"), Some(b.path().join("tool.exe")));
        assert_eq!(find_on_path(&path_of(&[a.path()]), "tool.exe"), None);
    }

    #[test]
    fn find_on_path_ignores_empty_and_relative_entries() {
        // Cargo runs unit tests with the crate dir as cwd, so `Cargo.toml` is reachable through an
        // empty entry and `lib.rs` through the relative entry `src`.
        assert!(Path::new("Cargo.toml").is_file() && Path::new("src").join("lib.rs").is_file());
        let abs = tempfile::tempdir().unwrap();
        let mut path = OsString::from(";src;");
        path.push(abs.path());
        path.push(";");
        assert_eq!(find_on_path(&path, "Cargo.toml"), None, "empty PATH entry probed the cwd");
        assert_eq!(find_on_path(OsStr::new(";src"), "lib.rs"), None, "relative PATH entry probed the cwd");
        touch(&abs.path().join("lib.rs"));
        assert_eq!(find_on_path(&path, "lib.rs"), Some(abs.path().join("lib.rs")));
    }

    // ---- resolve_claude ----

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
    fn resolve_claude_ignores_relative_path_entries() {
        let (_guard, rel) = relative_tempdir();
        touch(&rel.join("claude.exe"));
        touch(&rel.join("claude.cmd"));
        touch(&native_under(&rel));
        assert_eq!(resolve_claude(rel.as_os_str(), None), None, "relative PATH entry probed the cwd");
        let abs = tempfile::tempdir().unwrap();
        touch(&abs.path().join("claude.exe"));
        let got = resolve_claude(&path_of(&[Path::new(""), &rel, abs.path()]), None);
        assert_eq!(got, Some(abs.path().join("claude.exe")));
    }

    #[test]
    fn relative_override_is_not_used() {
        let (_guard, rel) = relative_tempdir();
        let rel_exe = rel.join("claude.exe");
        touch(&rel_exe);
        assert_eq!(resolve_claude(OsStr::new(""), Some(&rel_exe)), None);
    }

    // ---- claude_program (the Program::Claude branch of spawn_spec) ----

    #[test]
    fn session_env_override_pointing_at_a_file_is_used() {
        let custom = tempfile::tempdir().unwrap();
        let exe = custom.path().join("my-claude.exe");
        touch(&exe);
        let env = env_of(&[("KAAVA_CLAUDE_PATH", exe.as_os_str()), ("Path", OsStr::new(""))]);
        assert_eq!(claude_program(&env, None), Ok((exe, None)));
    }

    #[test]
    fn session_env_override_beats_the_process_override() {
        let custom = tempfile::tempdir().unwrap();
        let session_exe = custom.path().join("session-claude.exe");
        let process_exe = custom.path().join("process-claude.exe");
        touch(&session_exe);
        touch(&process_exe);
        let env = env_of(&[("kaava_claude_path", session_exe.as_os_str())]);
        let got = claude_program(&env, Some(process_exe.into_os_string()));
        assert_eq!(got, Ok((session_exe, None)));
    }

    #[test]
    fn process_override_applies_when_the_session_env_has_none() {
        let custom = tempfile::tempdir().unwrap();
        let process_exe = custom.path().join("process-claude.exe");
        touch(&process_exe);
        let got = claude_program(&env_of(&[]), Some(process_exe.clone().into_os_string()));
        assert_eq!(got, Ok((process_exe, None)));
    }

    #[test]
    fn empty_session_override_does_not_hide_the_process_override() {
        let custom = tempfile::tempdir().unwrap();
        let process_exe = custom.path().join("process-claude.exe");
        touch(&process_exe);
        let env = env_of(&[("KAAVA_CLAUDE_PATH", OsStr::new(""))]);
        assert_eq!(claude_program(&env, Some(process_exe.clone().into_os_string())), Ok((process_exe, None)));
    }

    #[test]
    fn missing_override_falls_through_to_path_with_a_warning() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.exe"));
        let missing = npm.path().join("nope").join("claude.exe");
        let path = path_of(&[npm.path()]);
        let env = env_of(&[("KAAVA_CLAUDE_PATH", missing.as_os_str()), ("PATH", &path)]);
        let (exe, warning) = claude_program(&env, None).unwrap();
        assert_eq!(exe, npm.path().join("claude.exe"));
        let warning = warning.expect("an unusable override must be reported");
        assert!(warning.contains("KAAVA_CLAUDE_PATH"), "{warning}");
        assert!(warning.contains(&missing.display().to_string()), "{warning}");
    }

    #[test]
    fn not_found_error_mentions_the_override_variable() {
        let empty = tempfile::tempdir().unwrap();
        let env = env_of(&[("PATH", empty.path().as_os_str())]);
        let err = claude_program(&env, None).unwrap_err();
        assert!(err.contains("not found") && err.contains("KAAVA_CLAUDE_PATH"), "{err}");
    }

    #[test]
    fn not_found_error_names_an_unusable_override() {
        let empty = tempfile::tempdir().unwrap();
        let missing = empty.path().join("claude.exe");
        let env = env_of(&[("PATH", empty.path().as_os_str()), ("KAAVA_CLAUDE_PATH", missing.as_os_str())]);
        let err = claude_program(&env, None).unwrap_err();
        assert!(err.contains("KAAVA_CLAUDE_PATH") && err.contains(&missing.display().to_string()), "{err}");
    }

    // ---- shell_program ----

    #[test]
    fn shell_prefers_pwsh_on_the_session_path() {
        let ps = tempfile::tempdir().unwrap();
        let pwsh = tempfile::tempdir().unwrap();
        touch(&ps.path().join("powershell.exe"));
        touch(&pwsh.path().join("pwsh.exe"));
        let env = env_of(&[("PATH", &path_of(&[ps.path(), pwsh.path()]))]);
        assert_eq!(shell_program(&env).0, pwsh.path().join("pwsh.exe"));
    }

    #[test]
    fn shell_falls_back_to_windows_powershell_on_the_session_path() {
        let ps = tempfile::tempdir().unwrap();
        touch(&ps.path().join("powershell.exe"));
        let env = env_of(&[("PATH", &path_of(&[ps.path()]))]);
        assert_eq!(shell_program(&env), (ps.path().join("powershell.exe"), vec!["-NoLogo".to_string()]));
    }

    #[test]
    fn shell_falls_back_to_system_root_windows_powershell() {
        let root = tempfile::tempdir().unwrap();
        let empty = tempfile::tempdir().unwrap();
        let env = env_of(&[("PATH", empty.path().as_os_str()), ("SystemRoot", root.path().as_os_str())]);
        let expected = root.path().join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        assert_eq!(shell_program(&env).0, expected);
    }

    #[test]
    fn shell_defaults_system_root_to_c_windows() {
        let empty = tempfile::tempdir().unwrap();
        let env = env_of(&[("PATH", empty.path().as_os_str())]);
        assert_eq!(shell_program(&env).0, PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"));
    }

    // ---- spawn_spec ----

    #[test]
    fn spawn_spec_shell_program_is_an_absolute_existing_file() {
        let spec = spawn_spec(Program::Shell, None, 80, 24).unwrap();
        assert!(spec.program.is_absolute() && spec.program.is_file(), "{:?}", spec.program);
    }

    #[test]
    fn spawn_spec_rejects_missing_working_directory() {
        let err = spawn_spec(Program::Shell, Some(r"C:\no\such\dir\kaava".into()), 80, 24).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn spawn_spec_rejects_relative_working_directory() {
        assert!(Path::new("src").is_dir(), "test needs a relative dir that exists");
        let err = spawn_spec(Program::Shell, Some("src".into()), 80, 24).unwrap_err();
        assert!(err.contains("absolute"), "{err}");
    }

    #[test]
    fn spawn_spec_uses_given_directory_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let spec = spawn_spec(Program::Shell, Some(dir.path().display().to_string()), 132, 41).unwrap();
        assert_eq!((spec.cwd.as_path(), spec.cols, spec.rows), (dir.path(), 132, 41));
    }

    #[test]
    fn spawn_spec_whitespace_cwd_means_home() {
        let spec = spawn_spec(Program::Shell, Some(" \t ".into()), 80, 24).unwrap();
        assert_eq!(spec.cwd, PathBuf::from(std::env::var_os("USERPROFILE").unwrap()));
    }

    #[test]
    fn spawn_spec_uses_fresh_profile_environment() {
        let spec = spawn_spec(Program::Shell, None, 80, 24).unwrap();
        let env = spec.env.clone().expect("sessions must get an explicit environment");
        assert_eq!(crate::environment::get(&env, "CARGO_MANIFEST_DIR"), None);
        assert_eq!(spec.cwd, PathBuf::from(std::env::var_os("USERPROFILE").unwrap()), "blank cwd = home");
    }

    /// Task B1, P2: a profile changes the environment only. The same program, arguments and folder
    /// as without it, and the environment exactly the user's plus the profile's diff.
    #[test]
    fn a_profiled_spec_differs_only_by_the_profiles_diff() {
        use kaava_ipc::{Profile, ProfileVar};
        let dir = tempfile::tempdir().unwrap();
        let cwd = Some(dir.path().display().to_string());
        // Against the spec before any profile code (not `spawn_spec`, which goes through it too).
        let plain = user_spawn_spec(Program::Shell, cwd.clone(), 80, 24).unwrap();
        assert_eq!(plain.args, ["-NoLogo"]);
        let user = plain.env.clone().unwrap();
        let removed = user.iter().find(|(k, _)| !k.eq_ignore_ascii_case("PATH")).map(|(k, _)| k.to_string_lossy().into_owned()).unwrap();
        let p = Profile { id: "p".into(), name: "AWS".into(), agent: "shell".into(), set: vec![ProfileVar::plain("KAAVATEST_PROFILE_ADDED", "yes")], unset: vec![removed.clone()], used_by: 0, overridden: vec![], shell: None };
        let (spec, keys) = spawn_spec_profiled(Program::Shell, cwd.clone(), 80, 24, Some(&p), &environment::NoSecrets).unwrap();
        assert!(keys.is_empty());
        assert_eq!((&spec.program, &spec.args, &spec.cwd), (&plain.program, &plain.args, &plain.cwd));
        let env = spec.env.clone().unwrap();
        let mut expect: Vec<_> = user.into_iter().filter(|(k, _)| k.to_string_lossy() != removed).collect();
        expect.push(("KAAVATEST_PROFILE_ADDED".into(), "yes".into()));
        assert_eq!(env, expect);
        // With no profile it is exactly `spawn_spec`'s.
        let (none, _) = spawn_spec_profiled(Program::Shell, cwd, 80, 24, None, &environment::NoSecrets).unwrap();
        assert_eq!(none.env, plain.env);
    }

    /// A shell profile's program (`kaava_ipc::shell`): found as given or on the tab's PATH (`.exe`,
    /// then `.com`, for a name without one), and refused when it is Claude Code (any case, by path
    /// or on PATH), a batch file, not a program, missing, or relative.
    #[test]
    fn a_commands_program_is_found_and_claude_and_batch_files_are_refused() {
        use kaava_ipc::ShellCommand;
        let dir = tempfile::tempdir().unwrap();
        let (bin, other) = (dir.path().join("bin"), dir.path().join("other"));
        for f in ["tool.exe", "old.com", "Claude.EXE", "run.cmd", "run.bat", "notes.txt"] {
            touch(&bin.join(f));
        }
        touch(&other.join("tool.exe"));
        let env = env_of(&[("PATH", &path_of(&[&bin, &other]))]);
        let found = |exe: &str| resolve_command(&env, &ShellCommand::new(exe, &[]));
        assert_eq!(found("tool").unwrap(), bin.join("tool.exe"), "the first PATH folder's, as .exe");
        assert_eq!(found("tool.exe").unwrap(), bin.join("tool.exe"));
        assert_eq!(found("old").unwrap(), bin.join("old.com"));
        let abs = other.join("tool.exe");
        assert_eq!(found(&abs.to_string_lossy()).unwrap(), abs, "an absolute path as it is");
        for claude in ["claude", "claude.exe", "CLAUDE"] {
            assert!(found(claude).unwrap_err().contains("Claude tab"), "{claude}");
        }
        assert!(found(&bin.join("Claude.EXE").to_string_lossy()).unwrap_err().contains("Claude tab"));
        assert!(found("run.cmd").unwrap_err().contains("batch file"));
        assert!(found(&bin.join("run.bat").to_string_lossy()).unwrap_err().contains("batch file"));
        assert!(found("notes.txt").unwrap_err().contains("not a program"));
        assert!(found("missing").unwrap_err().contains("not found on PATH"));
        assert!(found(&bin.join("missing.exe").to_string_lossy()).unwrap_err().contains("not a file"));
        assert!(found(r"bin\tool.exe").is_err(), "relative");
        assert!(found(&bin.to_string_lossy()).is_err(), "a folder");
    }

    /// The command's spec is a shell tab's spec (the user's environment, the folder) with its
    /// program found there and its arguments exactly as given, one each: none joined, split or
    /// changed, whatever spaces, quotes or backslashes they hold.
    #[test]
    fn a_command_spec_keeps_each_argument_as_given() {
        use kaava_ipc::ShellCommand;
        let dir = tempfile::tempdir().unwrap();
        let cwd = Some(dir.path().display().to_string());
        let args = ["/c", "echo \"hi there\"", r"C:\Program Files\", "", r"a\\b"];
        let (spec, _) = command_spec_profiled(&ShellCommand::new("cmd.exe", &args), cwd.clone(), 80, 24, None, &environment::NoSecrets).unwrap();
        assert_eq!(spec.args, args);
        assert!(spec.program.is_absolute() && spec.program.file_name().unwrap().eq_ignore_ascii_case("cmd.exe"), "{}", spec.program.display());
        let plain = user_spawn_spec(Program::Shell, cwd, 80, 24).unwrap();
        assert_eq!((&spec.cwd, &spec.env), (&plain.cwd, &plain.env));
        assert_eq!(command_label(&spec.program).to_ascii_lowercase(), "cmd");
    }
}
