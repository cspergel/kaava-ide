use std::{fmt, path::PathBuf};

use crate::environment::EnvVars;

#[derive(Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
    /// `Some`: the exact environment (normal sessions — built by `spawn_spec`).
    /// `None` (tests only): portable-pty's default, which on Windows is the supervisor's process
    /// environment overlaid with the HKLM/HKCU registry environment values — not a plain inherit.
    pub env: Option<EnvVars>,
}

/// Prints variable names only: session environments carry user secrets (API keys, tokens), and a
/// spec may end up in supervisor.log or a test failure message.
impl fmt::Debug for SpawnSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env_names: Option<Vec<_>> = self.env.as_ref().map(|e| e.iter().map(|(k, _)| k).collect());
        f.debug_struct("SpawnSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("env", &env_names)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn debug_output_hides_environment_values() {
        let spec = SpawnSpec {
            program: PathBuf::from(r"C:\x\pwsh.exe"),
            args: vec![],
            cwd: PathBuf::from(r"C:\"),
            cols: 80,
            rows: 24,
            env: Some(vec![(OsString::from("SECRET_TOKEN"), OsString::from("hunter2"))]),
        };
        let shown = format!("{spec:?}");
        assert!(shown.contains("SECRET_TOKEN") && shown.contains("pwsh.exe"), "{shown}");
        assert!(!shown.contains("hunter2"), "{shown}");
    }
}
