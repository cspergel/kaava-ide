//! Shell profiles: a shell tab that runs a program of the user's choice (cmd, WSL, Git Bash, ssh)
//! instead of PowerShell, as a Windows Terminal profile does ([`FEATURE_SHELL_COMMAND`]; approved
//! 2026-11-29, kaava-native M7 question 4).
//!
//! **On the wire, a command is a program and a list of arguments** ([`ShellCommand`]), never one
//! string for a shell to split: the supervisor quotes each argument for `CreateProcessW` exactly as
//! the MSVC runtime parses it, and nothing is concatenated or re-parsed. It is sent only in a
//! `spawn` of `program: shell` ([`crate::ClientMsg::Spawn`]'s `command`), only by a client whose
//! `welcome` lists [`FEATURE_SHELL_COMMAND`], and only from a profile the user picked by a click (or
//! the native client's settings file). Kaava never types into a tab, and the phone's bridge refuses
//! the field (as it refuses every `spawn`).
//!
//! **Never Claude.** A command whose program is `claude` is refused: a Claude tab starts by its own
//! path (`program: claude`), exactly as typed, with Kaava's Claude rules.
//!
//! A shell profile is a launch profile ([`crate::Profile`], `agent: "shell"`) with a [`ShellSpec`]:
//! its command, an optional starting folder, an icon and a colour. Its variables still apply to the
//! tab's environment as any profile's do. The supervisor also suggests profiles from Windows
//! Terminal's settings (read only) and the shells it finds installed ([`ShellSuggestion`]).

use serde::{Deserialize, Serialize};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor takes `command` in a shell
/// [`crate::ClientMsg::Spawn`], answers [`crate::ClientMsg::ShellSuggestions`], and keeps a
/// profile's [`ShellSpec`]. A client that does not see it never sends either.
pub const FEATURE_SHELL_COMMAND: &str = "shell_command";

/// The most arguments a command has.
pub const MAX_ARGS: usize = 64;
/// The longest argument, in bytes.
pub const MAX_ARG_BYTES: usize = 2048;
/// The longest program path, in bytes (Windows' long-path limit is 32 767 characters; a program
/// this long is a mistake).
pub const MAX_EXE_BYTES: usize = 1024;
/// The longest command line all told, in bytes (`CreateProcessW` takes 32 767 characters).
pub const MAX_COMMAND_BYTES: usize = 16 * 1024;
/// The longest icon or colour text, in bytes.
pub const MAX_LOOK_BYTES: usize = 512;

/// A shell tab's program and its arguments, each passed to the program as one argument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellCommand {
    /// An absolute path to the program, or a bare file name (`cmd.exe`, `wsl`) found on the tab's
    /// PATH when it starts (a name without an extension is looked for as `.exe`, then `.com`).
    pub exe: String,
    #[serde(default)]
    pub args: Vec<String>,
}

impl ShellCommand {
    pub fn new(exe: &str, args: &[&str]) -> Self {
        Self { exe: exe.into(), args: args.iter().map(|a| (*a).to_owned()).collect() }
    }
}

/// A shell profile's own part ([`crate::Profile::shell`]): what its tab runs, where, and how its
/// row looks. Only for a profile of `agent: "shell"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellSpec {
    pub command: ShellCommand,
    /// The folder its tab starts in (absent: the project's folder, else the user's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Shown beside its name: an emoji or a short glyph, or a path to an image (Windows Terminal's
    /// `icon`). Text only: Kaava never loads a path it names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Its tab's accent, `#rrggbb` (Windows Terminal's `tabColor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Where a suggestion came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellSource {
    /// A profile in Windows Terminal's `settings.json` (read, never written).
    WindowsTerminal,
    /// A shell found installed (`cmd.exe`, `wsl.exe`, Git Bash's `bash.exe`, PowerShell).
    Detected,
    /// A source a newer supervisor names.
    #[serde(other)]
    Unknown,
}

/// A shell profile the supervisor suggests: the user may start a tab with it, or save it as a
/// profile of their own. Nothing is saved until they do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellSuggestion {
    pub name: String,
    pub source: ShellSource,
    #[serde(flatten)]
    pub spec: ShellSpec,
}

/// Why a command is refused (in [`check`]'s `Err`, and the spawn's `error`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandRefusal {
    /// No program.
    Empty,
    /// A control character (a NUL, a newline, a tab, an escape) in the program or an argument.
    Control,
    /// Too many arguments, or one too long, or the whole too long.
    TooLong,
    /// The program is neither an absolute path nor a bare file name (`bin\x.exe`, `.\x`, `C:x`), or
    /// has a character no file name has.
    BadProgram,
}

impl std::fmt::Display for CommandRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            CommandRefusal::Empty => "the command has no program",
            CommandRefusal::Control => "the command has a control character in it",
            CommandRefusal::TooLong => "the command is too long (too many arguments, or one too long)",
            CommandRefusal::BadProgram => "the program must be an absolute path or a bare file name found on PATH",
        })
    }
}

/// A program that is a bare file name: no folder in it.
pub fn is_bare(exe: &str) -> bool {
    !exe.contains(['\\', '/', ':'])
}

/// Whether `exe` is an absolute Windows path: `C:\…` or `\\server\…` (`C:x` and `\x` are not).
pub fn is_absolute(exe: &str) -> bool {
    let b = exe.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || exe.starts_with(r"\\") || exe.starts_with("//")
}

/// The checks that need no file system: a program, no control character, the limits, and a program
/// that is an absolute path or a bare name with no character a file name can't have. The
/// supervisor then resolves the program at the spawn (and refuses Claude, and a batch file).
pub fn check(c: &ShellCommand) -> Result<(), CommandRefusal> {
    if c.exe.trim().is_empty() {
        return Err(CommandRefusal::Empty);
    }
    let control = |s: &str| s.chars().any(char::is_control);
    if control(&c.exe) || c.args.iter().any(|a| control(a)) {
        return Err(CommandRefusal::Control);
    }
    if c.exe.len() > MAX_EXE_BYTES || c.args.len() > MAX_ARGS || c.args.iter().any(|a| a.len() > MAX_ARG_BYTES) || c.exe.len() + c.args.iter().map(|a| a.len() + 3).sum::<usize>() > MAX_COMMAND_BYTES {
        return Err(CommandRefusal::TooLong);
    }
    if c.exe != c.exe.trim() || c.exe.contains(['"', '<', '>', '|', '*', '?']) || c.exe.ends_with(['\\', '/']) {
        return Err(CommandRefusal::BadProgram);
    }
    // After the drive's colon, a colon is no part of a path (`C:\x:y`, an alternate stream).
    let rest = if is_absolute(&c.exe) && c.exe.as_bytes()[1] == b':' { &c.exe[2..] } else { &c.exe[..] };
    if !(is_bare(&c.exe) || is_absolute(&c.exe)) || rest.contains(':') || matches!(c.exe.as_str(), "." | "..") {
        return Err(CommandRefusal::BadProgram);
    }
    Ok(())
}

/// A [`ShellSpec`]'s checks: its command's, and short text for its folder, icon and colour (a colour
/// is `#rrggbb`), none with a control character.
pub fn check_spec(s: &ShellSpec) -> Result<(), String> {
    check(&s.command).map_err(|r| r.to_string())?;
    for (what, v, max) in [("folder", &s.cwd, MAX_EXE_BYTES), ("icon", &s.icon, MAX_LOOK_BYTES), ("colour", &s.color, MAX_LOOK_BYTES)] {
        if let Some(v) = v
            && (v.len() > max || v.chars().any(char::is_control))
        {
            return Err(format!("the profile's {what} is too long or has a control character"));
        }
    }
    if let Some(c) = &s.cwd
        && !c.trim().is_empty()
        && !is_absolute(c.trim())
    {
        return Err("the profile's starting folder must be an absolute path".into());
    }
    if let Some(c) = &s.color
        && !(c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("the profile's colour must be #rrggbb".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_needs_a_program_and_no_control_characters() {
        assert_eq!(check(&ShellCommand::new("cmd.exe", &["/c", "echo hi"])), Ok(()));
        assert_eq!(check(&ShellCommand::new(r"C:\Program Files\Git\bin\bash.exe", &["--login", "-i"])), Ok(()));
        assert_eq!(check(&ShellCommand::new(r"\\server\share\tool.exe", &[])), Ok(()));
        assert_eq!(check(&ShellCommand::new("", &[])), Err(CommandRefusal::Empty));
        assert_eq!(check(&ShellCommand::new("   ", &[])), Err(CommandRefusal::Empty));
        for bad in ["a\0b", "a\nb", "a\tb", "a\x1b[31m", "a\rb", "a\u{7f}b"] {
            assert_eq!(check(&ShellCommand::new("cmd.exe", &["/c", bad])), Err(CommandRefusal::Control), "{bad:?}");
            assert_eq!(check(&ShellCommand::new(&format!("x{bad}.exe"), &[])), Err(CommandRefusal::Control), "{bad:?}");
        }
    }

    #[test]
    fn a_program_is_an_absolute_path_or_a_bare_name() {
        for bad in [r"bin\x.exe", r".\x.exe", r"..\x.exe", "C:x.exe", r"\x.exe", "x/y.exe", r#""cmd.exe""#, "cmd.exe ", " cmd.exe", r"C:\tools\", r"C:\x.exe:stream", "a|b", "*.exe", ".", ".."] {
            assert_eq!(check(&ShellCommand::new(bad, &[])), Err(CommandRefusal::BadProgram), "{bad:?}");
        }
        for good in ["wsl", "ssh.exe", r"C:\Windows\System32\cmd.exe", "C:/Windows/System32/cmd.exe"] {
            assert_eq!(check(&ShellCommand::new(good, &[])), Ok(()), "{good:?}");
        }
    }

    #[test]
    fn the_limits_hold_at_their_edges() {
        let long = "x".repeat(MAX_ARG_BYTES);
        assert_eq!(check(&ShellCommand { exe: "a.exe".into(), args: vec![long.clone()] }), Ok(()));
        assert_eq!(check(&ShellCommand { exe: "a.exe".into(), args: vec![format!("{long}x")] }), Err(CommandRefusal::TooLong));
        assert_eq!(check(&ShellCommand { exe: "a.exe".into(), args: vec!["a".into(); MAX_ARGS] }), Ok(()));
        assert_eq!(check(&ShellCommand { exe: "a.exe".into(), args: vec!["a".into(); MAX_ARGS + 1] }), Err(CommandRefusal::TooLong));
        assert_eq!(check(&ShellCommand { exe: format!(r"C:\{}", "x".repeat(MAX_EXE_BYTES)), args: vec![] }), Err(CommandRefusal::TooLong));
        assert_eq!(check(&ShellCommand { exe: "a.exe".into(), args: vec![long; 9] }), Err(CommandRefusal::TooLong), "the whole too long");
        // Spaces, quotes and backslashes in an argument are its own: nothing to refuse.
        assert_eq!(check(&ShellCommand::new("a.exe", &[r#"say "hi""#, r"C:\Program Files\", ""])), Ok(()));
    }

    #[test]
    fn a_specs_folder_icon_and_colour_are_checked() {
        let spec = |cwd: Option<&str>, color: Option<&str>| ShellSpec { command: ShellCommand::new("cmd.exe", &[]), cwd: cwd.map(Into::into), icon: Some("🐧".into()), color: color.map(Into::into) };
        assert_eq!(check_spec(&spec(Some(r"C:\work"), Some("#0C0C0C"))), Ok(()));
        assert!(check_spec(&spec(Some("work"), None)).is_err());
        assert!(check_spec(&spec(None, Some("red"))).is_err());
        assert!(check_spec(&spec(None, Some("#12345g"))).is_err());
        assert!(check_spec(&ShellSpec { icon: Some("a\nb".into()), ..spec(None, None) }).is_err());
        assert!(check_spec(&ShellSpec { command: ShellCommand::new("", &[]), ..spec(None, None) }).is_err());
    }
}
