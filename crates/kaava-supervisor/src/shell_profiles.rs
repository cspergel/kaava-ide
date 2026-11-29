//! The shell profiles Kaava suggests (`kaava_ipc::shell`; approved 2026-11-29): Windows Terminal's
//! own profiles, read from its `settings.json` (**read only**: Kaava never writes another app's
//! config, and no registry is touched), then the shells found installed (`cmd.exe`, `wsl.exe`, Git
//! Bash's `bash.exe`, PowerShell). A suggestion is only a suggestion: nothing starts until the
//! user clicks it, and nothing is saved until they save it as a profile.
//!
//! Windows Terminal keeps a profile's command as one string (`commandline`); it is split here,
//! once, by the rules Windows itself parses a command line with ([`split_command_line`]), and from
//! then on is a program and a list of arguments.

use std::path::{Path, PathBuf};

use kaava_ipc::{ShellCommand, ShellSource, ShellSpec, ShellSuggestion};

use crate::environment::{self, EnvVars};

/// The most suggestions sent.
pub const MAX_SUGGESTIONS: usize = 32;
/// The largest Windows Terminal settings file read.
const MAX_SETTINGS_BYTES: u64 = 2 * 1024 * 1024;

/// The suggestions for this user now: their environment as a new tab's, their Windows Terminal
/// settings files (each that exists, read only), and the shells installed.
pub fn suggestions() -> Vec<ShellSuggestion> {
    let env = environment::user_environment().unwrap_or_else(|_| std::env::vars_os().collect());
    let texts: Vec<String> = settings_paths(&env)
        .into_iter()
        .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() <= MAX_SETTINGS_BYTES))
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect();
    suggest(&env, &texts, &|p| p.is_file())
}

/// Where Windows Terminal keeps its settings: the Store app's, its Preview's, and an unpackaged
/// install's.
pub fn settings_paths(env: &EnvVars) -> Vec<PathBuf> {
    let Some(local) = environment::get(env, "LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()) else { return Vec::new() };
    vec![
        local.join(r"Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json"),
        local.join(r"Packages\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json"),
        local.join(r"Microsoft\Windows Terminal\settings.json"),
    ]
}

/// The suggestions from Windows Terminal settings `texts` (each a settings file's text) and the
/// shells `exists` finds, in that order, without two for the same program and arguments. Each one's
/// command passes `kaava_ipc::shell::check`, and none is Claude Code.
pub fn suggest(env: &EnvVars, texts: &[String], exists: &dyn Fn(&Path) -> bool) -> Vec<ShellSuggestion> {
    let mut out: Vec<ShellSuggestion> = Vec::new();
    // Two of Windows Terminal's for one program differ by their arguments (`wsl.exe -d Ubuntu`,
    // `-d Debian`); a shell found installed is left out when any suggestion runs its program.
    let push = |s: ShellSuggestion, out: &mut Vec<ShellSuggestion>| {
        let same = |a: &ShellCommand, b: &ShellCommand| file_name(&a.exe) == file_name(&b.exe) && (s.source == ShellSource::Detected || a.args == b.args);
        let claude = Path::new(&s.spec.command.exe).file_stem().is_some_and(|n| n.eq_ignore_ascii_case("claude"));
        if out.len() < MAX_SUGGESTIONS && !claude && kaava_ipc::shell::check_spec(&s.spec).is_ok() && !out.iter().any(|o| same(&o.spec.command, &s.spec.command)) {
            out.push(s);
        }
    };
    for t in texts {
        for s in windows_terminal(env, t) {
            push(s, &mut out);
        }
    }
    for s in detected(env, exists) {
        push(s, &mut out);
    }
    out
}

fn file_name(exe: &str) -> String {
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_ascii_lowercase();
    if Path::new(&name).extension().is_some() { name } else { format!("{name}.exe") }
}

fn var(env: &EnvVars, name: &str) -> Option<PathBuf> {
    environment::get(env, name).map(PathBuf::from).filter(|p| p.is_absolute())
}

fn found(name: &str, source: ShellSource, exe: PathBuf, args: &[&str]) -> ShellSuggestion {
    ShellSuggestion { name: name.into(), source, spec: ShellSpec { command: ShellCommand::new(&exe.to_string_lossy(), args), cwd: None, icon: None, color: None } }
}

/// The shells installed: Command Prompt, PowerShell 7 (on PATH), Windows PowerShell, WSL, Git Bash
/// (in its usual folders, or in the Git folder whose `cmd` folder is on PATH).
pub fn detected(env: &EnvVars, exists: &dyn Fn(&Path) -> bool) -> Vec<ShellSuggestion> {
    let path_var = environment::get(env, "PATH").unwrap_or_default();
    let on_path = |name: &str| std::env::split_paths(&path_var).filter(|d| d.is_absolute()).map(|d| d.join(name)).find(|p| exists(p));
    let system = var(env, "SystemRoot").unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("System32");
    let mut out = Vec::new();
    let cmd = system.join("cmd.exe");
    if exists(&cmd) {
        out.push(found("Command Prompt", ShellSource::Detected, cmd, &[]));
    }
    if let Some(pwsh) = on_path("pwsh.exe") {
        out.push(found("PowerShell", ShellSource::Detected, pwsh, &["-NoLogo"]));
    }
    let winps = system.join(r"WindowsPowerShell\v1.0\powershell.exe");
    if exists(&winps) {
        out.push(found("Windows PowerShell", ShellSource::Detected, winps, &["-NoLogo"]));
    }
    let wsl = system.join("wsl.exe");
    if exists(&wsl) {
        out.push(found("WSL", ShellSource::Detected, wsl, &[]));
    }
    let git_roots = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|v| var(env, v).map(|p| p.join("Git")))
        .chain(var(env, "LOCALAPPDATA").map(|p| p.join(r"Programs\Git")))
        // `<root>\cmd` on PATH: Git for Windows' own layout (its bash is in `<root>\bin`).
        .chain(std::env::split_paths(&path_var).filter(|d| d.is_absolute() && d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("cmd"))).filter_map(|d| d.parent().map(Path::to_path_buf)));
    if let Some(bash) = git_roots.map(|r| r.join(r"bin\bash.exe")).find(|p| exists(p)) {
        out.push(found("Git Bash", ShellSource::Detected, bash, &["--login", "-i"]));
    }
    out
}

/// Windows Terminal's profiles in one settings file's text (JSON with comments and trailing
/// commas): each that is not hidden and has a command it can be started with. A WSL distribution's
/// generated profile becomes `wsl.exe -d <name>`, and PowerShell 7's `pwsh.exe`; any other
/// generated profile without a `commandline` is left out.
pub fn windows_terminal(env: &EnvVars, text: &str) -> Vec<ShellSuggestion> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&strip_jsonc(text)) else { return Vec::new() };
    let profiles = &v["profiles"];
    let list = profiles.get("list").unwrap_or(profiles).as_array().cloned().unwrap_or_default();
    let defaults = profiles.get("defaults");
    let mut out = Vec::new();
    for p in list {
        let s = |k: &str| p.get(k).and_then(|x| x.as_str()).map(str::to_owned);
        if p.get("hidden").and_then(|h| h.as_bool()) == Some(true) {
            continue;
        }
        let Some(name) = s("name").filter(|n| !n.trim().is_empty()) else { continue };
        let line = match (s("commandline"), s("source").as_deref()) {
            (Some(c), _) => c,
            (None, Some("Windows.Terminal.Wsl")) => format!("wsl.exe -d \"{name}\""),
            (None, Some("Windows.Terminal.PowershellCore")) => "pwsh.exe".into(),
            _ => continue,
        };
        let argv = split_command_line(&expand(env, &line));
        let Some((exe, args)) = argv.split_first() else { continue };
        let cwd = s("startingDirectory")
            .or_else(|| defaults.and_then(|d| d.get("startingDirectory")).and_then(|x| x.as_str()).map(str::to_owned))
            .map(|d| expand(env, &d))
            .filter(|d| kaava_ipc::shell::is_absolute(d));
        // An icon that is a glyph or an emoji; a path or a URL is not shown (nor loaded).
        let icon = s("icon").filter(|i| i.chars().count() <= 8 && !i.contains(['\\', '/', ':', '.']));
        let color = s("tabColor").filter(|c| c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()));
        out.push(ShellSuggestion { name, source: ShellSource::WindowsTerminal, spec: ShellSpec { command: ShellCommand { exe: exe.clone(), args: args.to_vec() }, cwd, icon, color } });
    }
    out
}

/// `%NAME%` replaced by the variable's value, as Windows Terminal does; an undefined one is left.
pub fn expand(env: &EnvVars, s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        match after.find('%') {
            Some(j) if j > 0 && !after[..j].contains([' ', '\\', '"']) => {
                let name = &after[..j];
                match environment::get(env, name) {
                    Some(v) => out.push_str(&v.to_string_lossy()),
                    None => out.push_str(&rest[i..i + j + 2]),
                }
                rest = &after[j + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A command line split as Windows parses one (`CommandLineToArgvW`): the program, up to a space
/// or tab, quotes grouping and never escaped; then each argument by the MSVC runtime's rules
/// (`2n` backslashes and a quote: `n` backslashes and a quote that toggles; `2n+1`: `n` and a
/// literal quote; a doubled quote inside quotes is one literal quote; other backslashes as they
/// are).
pub fn split_command_line(line: &str) -> Vec<String> {
    let c: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() && (c[i] == ' ' || c[i] == '\t') {
        i += 1;
    }
    if i == c.len() {
        return out;
    }
    // The program.
    let mut prog = String::new();
    let mut quoted = false;
    while i < c.len() {
        match c[i] {
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => break,
            ch => prog.push(ch),
        }
        i += 1;
    }
    out.push(prog);
    loop {
        while i < c.len() && (c[i] == ' ' || c[i] == '\t') {
            i += 1;
        }
        if i == c.len() {
            return out;
        }
        let mut arg = String::new();
        let mut quoted = false;
        while i < c.len() {
            if !quoted && (c[i] == ' ' || c[i] == '\t') {
                break;
            }
            if c[i] == '\\' {
                let start = i;
                while i < c.len() && c[i] == '\\' {
                    i += 1;
                }
                let n = i - start;
                if i < c.len() && c[i] == '"' {
                    arg.extend(std::iter::repeat_n('\\', n / 2));
                    if n % 2 == 1 {
                        arg.push('"');
                        i += 1;
                    }
                } else {
                    arg.extend(std::iter::repeat_n('\\', n));
                }
                continue;
            }
            if c[i] == '"' {
                if quoted && i + 1 < c.len() && c[i + 1] == '"' {
                    arg.push('"');
                    i += 2;
                    continue;
                }
                quoted = !quoted;
                i += 1;
                continue;
            }
            arg.push(c[i]);
            i += 1;
        }
        out.push(arg);
    }
}

/// JSON with comments (`//`, `/* */`) and trailing commas made JSON: both taken out where they are
/// not inside a string.
pub fn strip_jsonc(text: &str) -> String {
    // Pass 1: comments out. Pass 2: a comma with only space before a `}` or `]` out.
    let mut plain = String::with_capacity(text.len());
    each_outside_strings(text, &mut plain, |c, i, out| match (c[i], c.get(i + 1)) {
        ('/', Some('/')) => c[i..].iter().position(|&x| x == '\n').map_or(c.len(), |n| i + n),
        ('/', Some('*')) => {
            let end = (i + 2..c.len().saturating_sub(1)).find(|&j| c[j] == '*' && c[j + 1] == '/').map_or(c.len(), |j| j + 2);
            out.push(' ');
            end
        }
        _ => {
            out.push(c[i]);
            i + 1
        }
    });
    let mut out = String::with_capacity(plain.len());
    each_outside_strings(&plain, &mut out, |c, i, out| {
        if c[i] == ',' && matches!(c[i + 1..].iter().find(|x| !x.is_whitespace()), Some('}' | ']')) {
            return i + 1;
        }
        out.push(c[i]);
        i + 1
    });
    out
}

/// Copies `text` to `out`, each string as it is, and hands each character outside one to `f`
/// (with the characters and its index), which writes what it keeps and says where to go on.
fn each_outside_strings(text: &str, out: &mut String, f: impl Fn(&[char], usize, &mut String) -> usize) {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '"' {
            out.push('"');
            i += 1;
            while i < c.len() {
                out.push(c[i]);
                if c[i] == '\\' && i + 1 < c.len() {
                    out.push(c[i + 1]);
                    i += 2;
                    continue;
                }
                i += 1;
                if c[i - 1] == '"' {
                    break;
                }
            }
            continue;
        }
        i = f(&c, i, out).max(i + 1);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> EnvVars {
        pairs.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect()
    }

    #[test]
    fn a_command_line_splits_as_windows_parses_it() {
        assert_eq!(split_command_line(r#"%SystemRoot%\System32\cmd.exe"#), [r"%SystemRoot%\System32\cmd.exe"]);
        assert_eq!(split_command_line(r#""C:\Program Files\Git\bin\bash.exe" --login -i"#), [r"C:\Program Files\Git\bin\bash.exe", "--login", "-i"]);
        assert_eq!(split_command_line(r#"wsl.exe -d "Ubuntu 24.04""#), ["wsl.exe", "-d", "Ubuntu 24.04"]);
        // The program's backslashes are never escapes; an argument's are only before a quote.
        assert_eq!(split_command_line(r#"C:\x\ a\\b "c\\" "d\"e" f\\\"g "#), [r"C:\x\", r"a\\b", r"c\", r#"d"e"#, r#"f\"g"#]);
        assert_eq!(split_command_line(r#"x "say ""hi""""#), ["x", r#"say "hi""#]);
        assert_eq!(split_command_line(r#"x """#), ["x", ""]);
        assert_eq!(split_command_line("  \t "), Vec::<String>::new());
        assert_eq!(split_command_line("ssh\tuser@host  -p 2222"), ["ssh", "user@host", "-p", "2222"]);
    }

    #[test]
    fn variables_expand_and_unknown_ones_stay() {
        let e = env(&[("SystemRoot", r"C:\Windows"), ("USERPROFILE", r"C:\Users\u")]);
        assert_eq!(expand(&e, r"%SystemRoot%\System32\cmd.exe"), r"C:\Windows\System32\cmd.exe");
        assert_eq!(expand(&e, "%systemroot%"), r"C:\Windows", "names as Windows compares them");
        assert_eq!(expand(&e, "%NOPE%x %USERPROFILE%"), r"%NOPE%x C:\Users\u");
        assert_eq!(expand(&e, "100% sure"), "100% sure");
        assert_eq!(expand(&e, "a%%b"), "a%%b");
    }

    #[test]
    fn comments_and_trailing_commas_go_and_strings_keep_theirs() {
        let t = "{\n // a comment\n \"a\": \"http://x/*y*/\", /* block */\n \"b\": [1, 2,],\n \"c\": {\"d\": \"e\\\"//\",}, // last\n}";
        let v: serde_json::Value = serde_json::from_str(&strip_jsonc(t)).unwrap();
        assert_eq!(v, serde_json::json!({"a": "http://x/*y*/", "b": [1, 2], "c": {"d": "e\"//"}}));
        let t = "[1, // one\n]";
        assert_eq!(serde_json::from_str::<serde_json::Value>(&strip_jsonc(t)).unwrap(), serde_json::json!([1]));
    }

    const WT: &str = r##"{
        "$schema": "https://aka.ms/terminal-profiles-schema",
        "defaultProfile": "{61c54bbd-c2c6-5271-96e7-009a87ff44bf}",
        "profiles": {
            "defaults": { "startingDirectory": "%USERPROFILE%" },
            "list": [
                // The usual ones.
                { "guid": "{61c54bbd-c2c6-5271-96e7-009a87ff44bf}", "name": "Windows PowerShell", "commandline": "%SystemRoot%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe", "hidden": false },
                { "guid": "{0caa0dad-35be-5f56-a8ff-afceeeaa6101}", "name": "Command Prompt", "commandline": "%SystemRoot%\\System32\\cmd.exe", "tabColor": "#0C0C0C", "icon": ">_" },
                { "guid": "{2c4de342-38b7-51cf-b940-2309a097f518}", "name": "Ubuntu", "source": "Windows.Terminal.Wsl", "startingDirectory": "~" },
                { "guid": "{b453ae62-4e3d-5e58-b989-0a998ec441b8}", "name": "Azure Cloud Shell", "source": "Windows.Terminal.Azure" },
                { "name": "Old", "commandline": "old.exe", "hidden": true },
                { "name": "Build box", "commandline": "ssh.exe -p 2222 \"dev@build box\"", "icon": "ms-appx:///ProfileIcons/x.png", "tabColor": "red", },
                { "name": "Claude", "commandline": "claude --continue" },
                { "name": "Relative", "commandline": "bin\\tool.exe" },
            ],
        },
    }"##;

    #[test]
    fn windows_terminals_profiles_become_commands_read_only() {
        let e = env(&[("SystemRoot", r"C:\Windows"), ("USERPROFILE", r"C:\Users\u")]);
        let got = suggest(&e, &[WT.to_owned()], &|_| false);
        let names: Vec<&str> = got.iter().map(|s| s.name.as_str()).collect();
        // Hidden, generated without a command (Azure), Claude Code and a relative program: left out.
        assert_eq!(names, ["Windows PowerShell", "Command Prompt", "Ubuntu", "Build box"]);
        assert!(got.iter().all(|s| s.source == ShellSource::WindowsTerminal));
        assert_eq!(got[0].spec.command, ShellCommand::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe", &[]));
        assert_eq!(got[0].spec.cwd.as_deref(), Some(r"C:\Users\u"), "the defaults' folder");
        assert_eq!((got[1].spec.icon.as_deref(), got[1].spec.color.as_deref()), (Some(">_"), Some("#0C0C0C")));
        assert_eq!(got[2].spec.command, ShellCommand::new("wsl.exe", &["-d", "Ubuntu"]));
        assert_eq!(got[2].spec.cwd, None, "`~` is no Windows folder");
        assert_eq!(got[3].spec.command, ShellCommand::new("ssh.exe", &["-p", "2222", "dev@build box"]));
        assert_eq!((got[3].spec.icon.as_deref(), got[3].spec.color.as_deref()), (None, None), "an image path and a colour name are not kept");
        // Not JSON at all: nothing, and no error.
        assert!(windows_terminal(&e, "not json").is_empty());
    }

    #[test]
    fn installed_shells_are_found_and_not_twice() {
        let e = env(&[("SystemRoot", r"C:\Windows"), ("ProgramFiles", r"C:\Program Files"), ("PATH", r"C:\Tools\pwsh;C:\Windows\System32")]);
        let have = [r"C:\Windows\System32\cmd.exe", r"C:\Windows\System32\wsl.exe", r"C:\Program Files\Git\bin\bash.exe", r"C:\Tools\pwsh\pwsh.exe"];
        let exists = |p: &Path| have.iter().any(|h| Path::new(h) == p);
        let got = detected(&e, &exists);
        let names: Vec<&str> = got.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Command Prompt", "PowerShell", "WSL", "Git Bash"]);
        assert_eq!(got[3].spec.command, ShellCommand::new(r"C:\Program Files\Git\bin\bash.exe", &["--login", "-i"]));
        // Windows Terminal's Command Prompt first; the detected one, the same program, not again.
        let both = suggest(&e, &[WT.to_owned()], &exists);
        assert_eq!(both.iter().filter(|s| file_name(&s.spec.command.exe) == "cmd.exe").count(), 1);
        assert_eq!(both.iter().find(|s| s.name == "Git Bash").map(|s| s.source), Some(ShellSource::Detected));
        // Git in the folder whose `cmd` is on PATH, in its own layout.
        let e = env(&[("SystemRoot", r"C:\Windows"), ("PATH", r"D:\Git\cmd")]);
        let have = [r"D:\Git\bin\bash.exe"];
        let got = detected(&e, &|p: &Path| have.iter().any(|h| Path::new(h) == p));
        assert_eq!(got.iter().map(|s| s.spec.command.exe.as_str()).collect::<Vec<_>>(), [r"D:\Git\bin\bash.exe"]);
    }

    /// Where the settings are read from: only under the user's own LOCALAPPDATA, three known files.
    #[test]
    fn the_settings_paths_are_windows_terminals_own() {
        let p = settings_paths(&env(&[("LOCALAPPDATA", r"C:\Users\u\AppData\Local")]));
        assert_eq!(p.len(), 3);
        assert!(p.iter().all(|p| p.starts_with(r"C:\Users\u\AppData\Local") && p.ends_with("settings.json")));
        assert!(settings_paths(&env(&[("LOCALAPPDATA", "relative")])).is_empty());
    }
}
