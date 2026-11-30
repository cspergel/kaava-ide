//! The ACP agents Kaava knows (AX2), pinned from the ACP registry at release (`v2026.11.28-cb1ae67`;
//! the ACP research §2), and the custom ACP command. Kaava installs nothing and reads no registry:
//! it starts what is on the user's PATH, or the exe the user picked.
//!
//! **Not here, ever:** Claude Code and Codex CLI (their ACP adapters, `claude-agent-acp` and
//! `codex-acp`, would replace the real TUI and the user's own `claude` with an adapter's): they keep
//! their terminal tabs. A custom command naming either is refused.
//!
//! **Resolve** ([`resolve`]), file checks only, no process started:
//! - `KAAVA_ACP_<ID>_PATH` (the tab's environment first, then the supervisor's): an absolute path to
//!   a program, used as it is (tests; a user's own build);
//! - else the first PATH folder with `<exe>.exe` (found: `path`), or npm's `<exe>.cmd` shim seen
//!   through to `node <entry.js>` (found: `npm`) as Codex's is: the entry is read from the shim's own
//!   line, else the package's `bin`, and must be inside that agent's own package; `node.exe` beside
//!   the shim first, else the PATH's. No `cmd.exe` is ever put under an agent.
//! - a `.cmd` with no package Kaava can see through (Cursor's, if so) is not started: the agent is
//!   "not installed" to Kaava, and the custom command is the way (the recording, H-A1, checks it).

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use kaava_ipc::acp::AcpFound;

use crate::environment::{self, EnvVars};

/// One known ACP agent.
#[derive(Debug)]
pub struct Known {
    /// Its short id (`launch.rs`'s key; `KAAVA_ACP_<ID>_PATH`).
    pub key: &'static str,
    /// Its wire id: `acp:<key>`.
    pub id: &'static str,
    pub label: &'static str,
    /// Its program's name on PATH, with no extension.
    pub exe: &'static str,
    /// Its npm package, when it is installed through npm.
    pub npm: Option<&'static str>,
}

/// The built-in table (AX2).
pub static KNOWN: &[Known] = &[
    Known { key: "opencode", id: "acp:opencode", label: "OpenCode", exe: "opencode", npm: Some("opencode-ai") },
    Known { key: "gemini", id: "acp:gemini", label: "Gemini CLI", exe: "gemini", npm: Some("@google/gemini-cli") },
    Known { key: "cursor", id: "acp:cursor", label: "Cursor", exe: "cursor-agent", npm: None },
    Known { key: "goose", id: "acp:goose", label: "Goose", exe: "goose", npm: None },
    Known { key: "copilot", id: "acp:copilot", label: "GitHub Copilot CLI", exe: "copilot", npm: Some("@github/copilot") },
    Known { key: "qwen", id: "acp:qwen", label: "Qwen Code", exe: "qwen", npm: Some("@qwen-code/qwen-code") },
    Known { key: "kimi", id: "acp:kimi", label: "Kimi CLI", exe: "kimi", npm: None },
];

/// The known agent of wire id `id`.
pub fn find(id: &str) -> Option<&'static Known> {
    KNOWN.iter().find(|k| k.id == id)
}

/// A program found for an agent: what to start, its own leading arguments (`entry.js`), and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub exe: PathBuf,
    pub lead: Vec<String>,
    pub found: AcpFound,
}

/// `KAAVA_ACP_<KEY>_PATH`.
pub fn override_var(k: &Known) -> String {
    format!("KAAVA_ACP_{}_PATH", k.key.to_ascii_uppercase())
}

/// Finds agent `k` for a tab whose fresh environment is `env` (see the module docs).
pub fn resolve(k: &Known, env: &EnvVars) -> Result<Resolved, String> {
    let var = override_var(k);
    let over = environment::get(env, &var).filter(|v| !v.is_empty()).or_else(|| std::env::var_os(&var).filter(|v| !v.is_empty())).map(PathBuf::from);
    if let Some(p) = over {
        let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if p.is_absolute() && p.is_file() && (ext == "exe" || ext == "com") {
            return Ok(Resolved { exe: p, lead: vec![], found: AcpFound::Path });
        }
        return Err(format!("{var}={} is not an absolute path to a program (.exe)", p.display()));
    }
    let path_var = environment::get(env, "PATH").unwrap_or_default();
    resolve_on_path(k, &path_var).ok_or_else(|| format!("{} is not found on PATH", k.label))
}

/// [`resolve`]'s PATH search alone.
pub fn resolve_on_path(k: &Known, path_var: &OsStr) -> Option<Resolved> {
    for dir in std::env::split_paths(path_var).filter(|d| d.is_absolute()) {
        let direct = dir.join(format!("{}.exe", k.exe));
        if direct.is_file() {
            return Some(Resolved { exe: direct, lead: vec![], found: AcpFound::Path });
        }
        let shim = dir.join(format!("{}.cmd", k.exe));
        if let (true, Some(pkg)) = (shim.is_file(), k.npm) {
            let Some(entry) = npm_entry(&dir, &shim, pkg, k.exe) else { continue };
            let node = Some(dir.join("node.exe")).filter(|n| n.is_file()).or_else(|| crate::programs::find_on_path(path_var, "node.exe"));
            if let Some(node) = node {
                return Some(Resolved { exe: node, lead: vec![entry.to_string_lossy().into_owned()], found: AcpFound::Npm });
            }
        }
    }
    None
}

/// The entry script npm's shim `shim` (in folder `dir`) runs for package `pkg`'s program `bin`: from
/// the shim's `"%dp0%\node_modules\…\x.js"`, else the package's `package.json` `bin`; only a file
/// inside `dir\node_modules\<pkg>` (never `..`, never elsewhere).
fn npm_entry(dir: &Path, shim: &Path, pkg: &str, bin: &str) -> Option<PathBuf> {
    let root = pkg.split('/').fold(dir.join("node_modules"), |p, s| p.join(s));
    let inside = |p: &Path| -> Option<PathBuf> {
        let rel = p.strip_prefix(&root).ok()?;
        let ok = rel.components().all(|c| matches!(c, std::path::Component::Normal(_)));
        let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        (ok && matches!(ext.as_str(), "js" | "mjs" | "cjs") && p.is_file()).then(|| p.to_path_buf())
    };
    // The shim's own line (npm's cmd-shim): `"%dp0%\node_modules\@scope\pkg\dist\index.js" %*`.
    if let Ok(text) = std::fs::read(shim) {
        let text = String::from_utf8_lossy(&text[..text.len().min(16 * 1024)]).into_owned();
        for marker in ["\"%dp0%\\", "\"%~dp0\\"] {
            for part in text.split(marker).skip(1) {
                let Some(rel) = part.split('"').next() else { continue };
                if let Some(p) = inside(&dir.join(rel)) {
                    return Some(p);
                }
            }
        }
    }
    // The package's own `bin`.
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("package.json")).ok()?).ok()?;
    let rel = match manifest.get("bin")? {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(o) => o.get(bin)?.as_str()?.to_owned(),
        _ => return None,
    };
    inside(&root.join(rel.replace('/', "\\")))
}

/// The program stems a custom ACP command may never be (the ACP plan's hard rules): Claude Code
/// and Codex, and their ACP adapters.
const NEVER: &[&str] = &["claude", "codex", "claude-agent-acp", "claude-code-acp", "codex-acp"];

/// A custom ACP command's program, found for a tab: a shell profile's command rules (argv only, no
/// control characters, the limits; an absolute file or a bare name on PATH as `.exe`, then `.com`;
/// no batch file; never Claude Code), and never Codex or an ACP adapter of either.
pub fn resolve_custom(c: &kaava_ipc::ShellCommand, env: &EnvVars) -> Result<PathBuf, String> {
    let stem = |p: &str| Path::new(p).file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if NEVER.contains(&stem(&c.exe).as_str()) {
        return Err("Claude Code and Codex keep their terminal tabs: they are never started over ACP".into());
    }
    let exe = crate::programs::resolve_command(env, c)?;
    if NEVER.contains(&stem(&exe.to_string_lossy()).as_str()) {
        return Err("Claude Code and Codex keep their terminal tabs: they are never started over ACP".into());
    }
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: &Path, body: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    const SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@google\\gemini-cli\\dist\\index.js\" %*\r\n";

    #[test]
    fn the_table_has_no_claude_or_codex_and_every_row_has_its_arguments() {
        for k in KNOWN {
            assert_eq!(k.id, format!("acp:{}", k.key));
            assert!(super::super::launch::acp_args(k.key).is_some(), "{}", k.key);
            assert!(!NEVER.contains(&k.exe) && !k.id.contains("claude") && !k.id.contains("codex"), "{}", k.id);
        }
        assert_eq!(super::super::launch::ids().count(), KNOWN.len());
    }

    /// The npm shims of Gemini, Copilot and Qwen (fixture trees): seen through to `node` and the
    /// entry the shim names, else the package's `bin`; never outside the package.
    #[test]
    fn npm_shims_resolve_to_node_and_the_packages_own_entry() {
        let npm = tempfile::tempdir().unwrap();
        let path = std::env::join_paths([npm.path()]).unwrap();
        touch(&npm.path().join("node.exe"), "");
        // Gemini: the shim's own line.
        touch(&npm.path().join("gemini.cmd"), SHIM);
        let entry = npm.path().join(r"node_modules\@google\gemini-cli\dist\index.js");
        touch(&entry, "");
        let g = resolve_on_path(find("acp:gemini").unwrap(), &path).unwrap();
        assert_eq!(g, Resolved { exe: npm.path().join("node.exe"), lead: vec![entry.to_string_lossy().into_owned()], found: AcpFound::Npm });
        // Copilot: a shim with no line Kaava reads; the package's `bin` object.
        touch(&npm.path().join("copilot.cmd"), "@echo off\r\nnode something %*\r\n");
        touch(&npm.path().join(r"node_modules\@github\copilot\package.json"), r#"{"bin": {"copilot": "npm-loader.js"}}"#);
        assert_eq!(resolve_on_path(find("acp:copilot").unwrap(), &path), None, "the bin's file is not there yet");
        let loader = npm.path().join(r"node_modules\@github\copilot\npm-loader.js");
        touch(&loader, "");
        assert_eq!(resolve_on_path(find("acp:copilot").unwrap(), &path).unwrap().lead, [loader.to_string_lossy().into_owned()]);
        // Qwen: a `bin` string; and a shim that points outside the package is not followed.
        touch(&npm.path().join("qwen.cmd"), "\"%dp0%\\node_modules\\evil\\x.js\" %*\r\n\"%dp0%\\node_modules\\@qwen-code\\qwen-code\\..\\..\\evil\\x.js\"");
        touch(&npm.path().join(r"node_modules\evil\x.js"), "");
        touch(&npm.path().join(r"node_modules\@qwen-code\qwen-code\package.json"), r#"{"bin": "cli.js"}"#);
        assert_eq!(resolve_on_path(find("acp:qwen").unwrap(), &path), None);
        let cli = npm.path().join(r"node_modules\@qwen-code\qwen-code\cli.js");
        touch(&cli, "");
        assert_eq!(resolve_on_path(find("acp:qwen").unwrap(), &path).unwrap().lead, [cli.to_string_lossy().into_owned()]);
        // A native exe earlier on PATH wins; a `.cmd` with no package (Cursor's) is not started.
        let native = tempfile::tempdir().unwrap();
        touch(&native.path().join("gemini.exe"), "");
        touch(&native.path().join("cursor-agent.cmd"), "@echo off\r\n\"%~dp0\\cursor-agent.exe\" %*");
        let both = std::env::join_paths([native.path(), npm.path()]).unwrap();
        assert_eq!(resolve_on_path(find("acp:gemini").unwrap(), &both).unwrap(), Resolved { exe: native.path().join("gemini.exe"), lead: vec![], found: AcpFound::Path });
        assert_eq!(resolve_on_path(find("acp:cursor").unwrap(), &both), None);
    }

    /// The custom command's checks are the shell profiles' (argv only, no batch file, never
    /// Claude), and never Codex or an adapter.
    #[test]
    fn a_custom_command_is_refused_when_it_names_claude_codex_or_a_batch_file() {
        use kaava_ipc::ShellCommand;
        let dir = tempfile::tempdir().unwrap();
        for f in ["agent.exe", "claude.exe", "codex.exe", "codex-acp.exe", "claude-agent-acp.exe", "run.cmd", "run.bat"] {
            touch(&dir.path().join(f), "");
        }
        let env: EnvVars = vec![("PATH".into(), dir.path().as_os_str().to_owned())];
        let r = |exe: &str, args: &[&str]| resolve_custom(&ShellCommand::new(exe, args), &env);
        assert_eq!(r("agent", &["--acp"]).unwrap(), dir.path().join("agent.exe"));
        for bad in ["claude", "codex", "Codex.EXE", "codex-acp", "claude-agent-acp"] {
            assert!(r(bad, &[]).unwrap_err().contains("terminal tabs") || r(bad, &[]).unwrap_err().contains("Claude tab"), "{bad}");
        }
        assert!(r(&dir.path().join("codex.exe").to_string_lossy(), &[]).is_err());
        assert!(r("run.cmd", &[]).unwrap_err().contains("batch file"));
        assert!(r("run.bat", &[]).unwrap_err().contains("batch file"));
        assert!(r("agent", &["a\nb"]).unwrap_err().contains("control character"));
        assert!(r(r"bin\agent.exe", &[]).is_err(), "relative");
        assert!(r("", &[]).is_err());
    }
}
