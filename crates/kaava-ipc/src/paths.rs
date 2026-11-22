use std::{io, path::PathBuf};

/// Where the supervisor keeps its endpoint file and log. `KAAVA_STATE_DIR` overrides (tests use it).
pub fn state_dir() -> io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("KAAVA_STATE_DIR") {
        return Ok(PathBuf::from(dir));
    }
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Kaava"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))
}
