use std::path::PathBuf;

use crate::environment::EnvVars;

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
    /// `Some`: the exact environment (normal sessions — built by `spawn_spec`).
    /// `None`: inherit the supervisor's (tests only).
    pub env: Option<EnvVars>,
}
