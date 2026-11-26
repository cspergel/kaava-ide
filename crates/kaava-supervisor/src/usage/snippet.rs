//! The line the user adds to their own Claude settings to turn exact limits on (the quota
//! forecaster plan, §2.3): Kaava shows it with **Copy** and never writes it (the controller plan's
//! MC9). **This module writes nothing** (the test `this_module_never_writes` and the repo-safety
//! harness's S5s hold it to that): it reads `settings.json` once, to show the user's own status
//! line inside the new one.
//!
//! How the user's status line is kept, exactly as it was (Claude Code 2.1.330's own rules, read
//! from its bundled code: a status line runs through Git Bash when Git Bash is found, else through
//! PowerShell; Git Bash is found at `CLAUDE_CODE_GIT_BASH_PATH`, else `C:\Program Files\Git\bin`,
//! `C:\Program Files (x86)\Git\bin`, else beside the git on `PATH`):
//! - **Git Bash:** `kaava-statusline --tee | <their command>`. Their command runs in Claude's own
//!   shell, as before, reading the same bytes: the shim copies stdin to stdout unchanged, and the
//!   pipe's exit code is theirs. A command with a list or a comment in it (`;`, `&`, `|`, `#`, a
//!   newline) is wrapped as a group, `{ <their command>⏎}`, so all of it reads the pipe. A first
//!   word ending in `.sh` gets the `bash ` Claude Code would have put in front of it.
//! - **PowerShell:** `kaava-statusline --then <their command>`, because PowerShell re-encodes
//!   text piped between programs. PowerShell parses their command's words as before and hands them
//!   to the shim, which runs the program with them. That holds for a plain command (a program and
//!   its arguments); anything else (a pipeline, a script block, a `.ps1` run by name, quotes of
//!   both kinds) is not chained, and the sheet says why rather than guess.
//! - **No status line:** the shim alone. It prints nothing, so Claude Code shows an empty custom
//!   status line (which also hides some footer hints): the sheet says so.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

/// The longest settings file read.
pub const SETTINGS_MAX: u64 = 1 << 20;

/// The shell Claude Code runs a status line in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shell {
    GitBash(PathBuf),
    PowerShell,
}

/// Claude Code's rule for finding Git Bash (see the module docs): `env_path` is
/// `CLAUDE_CODE_GIT_BASH_PATH`, `git` the git program found on `PATH`, `exists` a file test.
pub fn claude_shell(env_path: Option<&Path>, git: Option<&Path>, exists: impl Fn(&Path) -> bool) -> Shell {
    if let Some(p) = env_path {
        let name = p.file_name().and_then(|n| n.to_str()).map(str::to_ascii_lowercase);
        if matches!(name.as_deref(), Some("bash.exe" | "sh.exe" | "bash" | "sh")) && exists(p) {
            return Shell::GitBash(p.to_path_buf());
        }
    }
    for fixed in [r"C:\Program Files\Git\bin\bash.exe", r"C:\Program Files (x86)\Git\bin\bash.exe"] {
        if exists(Path::new(fixed)) {
            return Shell::GitBash(PathBuf::from(fixed));
        }
    }
    // Claude Code takes `<git>\..\..\bin\bash.exe` of the git on PATH (`Git\cmd\git.exe`). Kaava's
    // git is the git wrapper's (`git::git_exe`, deeper in the same install): the install's
    // `bin\bash.exe` is looked for a few folders up.
    if let Some(g) = git {
        for dir in g.ancestors().skip(1).take(4) {
            let bash = dir.join("bin").join("bash.exe");
            if exists(&bash) {
                return Shell::GitBash(bash);
            }
        }
    }
    Shell::PowerShell
}

/// The shell on this PC, by [`claude_shell`].
pub fn this_pc_shell() -> Shell {
    let env = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").filter(|v| !v.is_empty()).map(PathBuf::from);
    claude_shell(env.as_deref(), crate::git::git_exe(), |p| p.is_file())
}

/// The user's Claude settings file: `settings.json` in Claude's folder (never the real one in a
/// test: `claude_dir`).
pub fn settings_path() -> Option<PathBuf> {
    crate::agents::claude::claude_dir(None).map(|d| d.join("settings.json"))
}

/// Reads the settings file, read-only (open, one read, close); `None` if it is missing or too big.
pub fn read_settings(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let f = crate::agents::claude::tail::open_shared(path).ok()?;
    let mut bytes = Vec::new();
    f.take(SETTINGS_MAX + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= SETTINGS_MAX).then_some(bytes)
}

/// What the sheet shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    /// The `"statusLine": {…}` entry to put in the settings, with Copy; `None` when Kaava can't
    /// chain the user's status line safely (`note` says why).
    pub entry: Option<String>,
    /// The new `command`.
    pub command: Option<String>,
    /// The user's own `statusLine.command`, if any.
    pub existing_command: Option<String>,
    /// The status-line command's path, as written in `command`.
    pub installed_path: String,
    /// Exact limits are already on: the user's status line runs `kaava-statusline` already.
    pub already: bool,
    pub note: Option<&'static str>,
}

pub const NOTE_EMPTY: &str = "You have no status line yet: with this one, Claude Code shows an empty status line, and hides some footer hints such as \"? for shortcuts\".";
pub const NOTE_UNREADABLE: &str = "Kaava could not read your Claude settings as JSON, so it can't tell whether you have a status line of your own. Fix the file first, or add the line by hand around yours.";
pub const NOTE_POWERSHELL: &str = "Your status line uses PowerShell syntax that Kaava can't chain without changing it (a pipeline, a script block, a .ps1 run by name, or quotes of both kinds). Put it in a script and point your status line at the script (powershell -NoProfile -File <script>), then come back here.";

/// The exe's path as Claude's shell takes it: forward slashes (Git Bash eats backslashes), quoted
/// when it holds anything but plain path characters.
fn exe_word(exe: &Path, shell: &Shell) -> String {
    let p = exe.to_string_lossy().replace('\\', "/");
    let plain = !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./:-+=,@%".contains(&b));
    match (shell, plain) {
        (_, true) => p,
        // Single quotes, and a quote in the path as '"'"' (no backslash: see above).
        (Shell::GitBash(_), false) => format!("'{}'", p.replace('\'', "'\"'\"'")),
        (Shell::PowerShell, false) => format!("& '{}'", p.replace('\'', "''")),
    }
}

/// The first word of a command as Claude Code reads it for its `.sh` rule (quotes and a
/// backslash-escaped character taken as they are).
fn first_word(cmd: &str) -> String {
    let s = cmd.trim();
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {
                for d in chars.by_ref() {
                    if d == c {
                        break;
                    }
                    out.push(d);
                }
            }
            '\\' => {
                if let Some(d) = chars.next() {
                    out.push(d);
                }
            }
            c if c.is_whitespace() => break,
            c => out.push(c),
        }
    }
    out
}

/// The new command for the user's own `existing` (see the module docs), or `None` if it can't be
/// chained unchanged.
pub fn chained(exe: &Path, existing: Option<&str>, shell: &Shell) -> Option<String> {
    let me = exe_word(exe, shell);
    let Some(theirs) = existing.map(str::trim).filter(|c| !c.is_empty()) else { return Some(me) };
    match shell {
        Shell::GitBash(_) => {
            let theirs = if first_word(theirs).ends_with(".sh") { format!("bash {theirs}") } else { theirs.to_owned() };
            let list = theirs.contains([';', '&', '|', '#', '\n', '\r']);
            Some(if list { format!("{me} --tee | {{ {theirs}\n}}") } else { format!("{me} --tee | {theirs}") })
        }
        Shell::PowerShell => {
            let theirs = theirs.strip_prefix("& ").map_or(theirs, str::trim_start);
            let syntax = theirs.contains(['|', ';', '&', '{', '}', '(', ')', '<', '>', '`', '\n', '\r']) || (theirs.contains('\'') && theirs.contains('"'));
            let script = first_word(theirs).to_ascii_lowercase().ends_with(".ps1");
            (!syntax && !script).then(|| format!("{me} --then {theirs}"))
        }
    }
}

/// The sheet's snippet, from the settings file's bytes (`None`: no file), the status-line
/// command's path, and the shell (see the module docs).
pub fn snippet(settings: Option<&[u8]>, exe: &Path, shell: &Shell) -> Snippet {
    let installed_path = exe_word(exe, shell);
    let parsed = settings.map(|b| serde_json::from_slice::<Value>(b).ok().filter(Value::is_object));
    let unreadable = matches!(parsed, Some(None));
    let current: Option<Map<String, Value>> = parsed.flatten().and_then(|v| v.get("statusLine").and_then(Value::as_object).cloned());
    let existing_command = current.as_ref().and_then(|s| s.get("command")).and_then(Value::as_str).map(str::to_owned).filter(|c| !c.trim().is_empty());
    let base = Snippet { entry: None, command: None, existing_command: existing_command.clone(), installed_path, already: false, note: None };
    if unreadable {
        return Snippet { note: Some(NOTE_UNREADABLE), ..base };
    }
    let entry = |obj: &Map<String, Value>| format!("\"statusLine\": {}", serde_json::to_string_pretty(obj).unwrap_or_default());
    if let (Some(obj), Some(c)) = (&current, &existing_command)
        && c.contains("kaava-statusline")
    {
        return Snippet { entry: Some(entry(obj)), command: Some(c.clone()), already: true, ..base };
    }
    let Some(command) = chained(exe, existing_command.as_deref(), shell) else {
        return Snippet { note: Some(NOTE_POWERSHELL), ..base };
    };
    // Their other statusLine settings (padding, refreshInterval, …) are kept as they are.
    let mut obj = current.filter(|_| existing_command.is_some()).unwrap_or_default();
    obj.insert("type".into(), Value::String("command".into()));
    obj.insert("command".into(), Value::String(command.clone()));
    let note = existing_command.is_none().then_some(NOTE_EMPTY);
    Snippet { entry: Some(entry(&obj)), command: Some(command), note, ..base }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\Kaava\kaava-statusline.exe";
    fn bash() -> Shell {
        Shell::GitBash(PathBuf::from(r"C:\Program Files\Git\bin\bash.exe"))
    }

    fn settings(status: Value) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({ "model": "opus", "statusLine": status, "hooks": {} })).unwrap()
    }

    #[test]
    fn git_bash_is_found_as_claude_code_finds_it() {
        let has = |set: &'static [&'static str]| move |p: &Path| set.iter().any(|s| Path::new(s) == p);
        let env = Path::new(r"D:\tools\bash.exe");
        assert_eq!(claude_shell(Some(env), None, has(&[r"D:\tools\bash.exe"])), Shell::GitBash(env.into()));
        assert_eq!(claude_shell(Some(Path::new(r"D:\tools\zsh.exe")), None, has(&[r"D:\tools\zsh.exe"])), Shell::PowerShell, "not a bash or sh: ignored");
        assert_eq!(claude_shell(Some(env), None, has(&[])), Shell::PowerShell, "missing: ignored");
        const X86: &str = r"C:\Program Files (x86)\Git\bin\bash.exe";
        assert_eq!(claude_shell(None, None, has(&[X86])), Shell::GitBash(X86.into()));
        let git = Path::new(r"E:\Git\mingw64\libexec\git-core\git.exe");
        assert_eq!(claude_shell(None, Some(git), has(&[r"E:\Git\bin\bash.exe"])), Shell::GitBash(r"E:\Git\bin\bash.exe".into()));
        assert_eq!(claude_shell(None, Some(Path::new(r"E:\Git\cmd\git.exe")), has(&[r"E:\Git\bin\bash.exe"])), Shell::GitBash(r"E:\Git\bin\bash.exe".into()));
        assert_eq!(claude_shell(None, Some(git), has(&[])), Shell::PowerShell);
    }

    #[test]
    fn git_bash_pipes_into_their_command_unchanged() {
        let s = snippet(Some(&settings(serde_json::json!({ "type": "command", "command": "node ~/.claude/line.js", "padding": 2 }))), Path::new(EXE), &bash());
        assert_eq!(s.command.as_deref(), Some("'C:/Program Files/Kaava/kaava-statusline.exe' --tee | node ~/.claude/line.js"));
        assert_eq!(s.existing_command.as_deref(), Some("node ~/.claude/line.js"));
        let entry: Value = serde_json::from_str(s.entry.as_deref().unwrap().strip_prefix("\"statusLine\": ").unwrap()).unwrap();
        assert_eq!(entry, serde_json::json!({ "type": "command", "command": s.command.unwrap(), "padding": 2 }), "their padding kept");
        assert!(!s.already && s.note.is_none());
    }

    #[test]
    fn git_bash_groups_a_list_and_adds_bash_to_a_script_as_claude_code_does() {
        let exe = Path::new(r"C:\K\kaava-statusline.exe");
        assert_eq!(chained(exe, Some("cd ~ && ./line.sh"), &bash()).unwrap(), "C:/K/kaava-statusline.exe --tee | { cd ~ && ./line.sh\n}");
        assert_eq!(chained(exe, Some("line # a comment"), &bash()).unwrap(), "C:/K/kaava-statusline.exe --tee | { line # a comment\n}");
        assert_eq!(chained(exe, Some("~/.claude/statusline.sh"), &bash()).unwrap(), "C:/K/kaava-statusline.exe --tee | bash ~/.claude/statusline.sh");
        assert_eq!(chained(exe, Some("'my dir/s.sh' x"), &bash()).unwrap(), "C:/K/kaava-statusline.exe --tee | bash 'my dir/s.sh' x");
        assert_eq!(chained(exe, Some("s.shx"), &bash()).unwrap(), "C:/K/kaava-statusline.exe --tee | s.shx", "not .sh: no bash added");
        assert_eq!(chained(Path::new(r"C:\it's\k.exe"), None, &bash()).unwrap(), "'C:/it'\"'\"'s/k.exe'", "a quote in the path, with no backslash");
    }

    #[test]
    fn powershell_runs_a_plain_command_after_then_and_refuses_the_rest() {
        let ps = Shell::PowerShell;
        let exe = Path::new(EXE);
        assert_eq!(chained(exe, Some("powershell -NoProfile -File C:/Users/USER/.claude/line.ps1"), &ps).unwrap(), "& 'C:/Program Files/Kaava/kaava-statusline.exe' --then powershell -NoProfile -File C:/Users/USER/.claude/line.ps1");
        assert_eq!(chained(exe, Some("& 'C:/my tools/line.exe' -x"), &ps).unwrap(), "& 'C:/Program Files/Kaava/kaava-statusline.exe' --then 'C:/my tools/line.exe' -x", "their call operator dropped: the shim is the call now");
        for no in ["Get-Content x | Out-String", "a; b", "& { 'hi' }", "C:/x/line.ps1", "node 'a \"b\"'", "a > out.txt", "$(Get-Date)"] {
            assert_eq!(chained(exe, Some(no), &ps), None, "{no}");
        }
        let s = snippet(Some(&settings(serde_json::json!({ "type": "command", "command": "a | b" }))), exe, &ps);
        assert_eq!((s.entry, s.command, s.note), (None, None, Some(NOTE_POWERSHELL)));
        assert_eq!(s.existing_command.as_deref(), Some("a | b"));
    }

    #[test]
    fn no_status_line_is_the_shim_alone_and_says_what_that_shows() {
        for settings in [None, Some(b"{}".to_vec()), Some(settings(serde_json::json!({ "type": "command", "command": "  " })))] {
            let s = snippet(settings.as_deref(), Path::new(r"C:\K\kaava-statusline.exe"), &bash());
            assert_eq!(s.command.as_deref(), Some("C:/K/kaava-statusline.exe"));
            assert_eq!(s.note, Some(NOTE_EMPTY));
            assert_eq!(s.existing_command, None);
        }
    }

    #[test]
    fn an_unreadable_settings_file_offers_nothing() {
        for bad in [&b"{ \"statusLine\": "[..], b"[1, 2]", b"\xff"] {
            let s = snippet(Some(bad), Path::new(EXE), &bash());
            assert_eq!((s.entry, s.command, s.note), (None, None, Some(NOTE_UNREADABLE)));
        }
    }

    #[test]
    fn a_status_line_that_runs_kaava_already_is_left_as_it_is() {
        let cmd = "'C:/Program Files/Kaava/kaava-statusline.exe' --tee | node ~/l.js";
        let s = snippet(Some(&settings(serde_json::json!({ "type": "command", "command": cmd }))), Path::new(EXE), &bash());
        assert!(s.already);
        assert_eq!(s.command.as_deref(), Some(cmd), "not chained twice");
    }

    #[test]
    fn reading_the_settings_changes_nothing_in_them() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let bytes = settings(serde_json::json!({ "type": "command", "command": "node l.js" }));
        std::fs::write(&p, &bytes).unwrap();
        let before = std::fs::metadata(&p).unwrap().modified().unwrap();
        let read = read_settings(&p).unwrap();
        let _ = snippet(Some(&read), Path::new(EXE), &bash());
        assert_eq!(std::fs::read(&p).unwrap(), bytes);
        assert_eq!(std::fs::metadata(&p).unwrap().modified().unwrap(), before);
        assert_eq!(read_settings(&dir.path().join("missing.json")), None);
    }

    /// U9: a write-call grep over this module's code before its tests (the harness's S5s list).
    #[test]
    fn this_module_never_writes() {
        let src = include_str!("snippet.rs");
        let code = &src[..src.find("#[cfg(test)]").unwrap()];
        for call in ["fs::write", "File::create", "OpenOptions", "fs::rename", "remove_file", "remove_dir", "create_dir", "set_permissions", "fs::copy", "hard_link", "symlink", ".write("] {
            assert!(!code.contains(call), "{call} in snippet.rs");
        }
    }
}
