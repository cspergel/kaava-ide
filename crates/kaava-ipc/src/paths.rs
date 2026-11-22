use std::{ffi::OsString, io, path::PathBuf};

/// Where the supervisor keeps its endpoint file and log. A non-empty `KAAVA_STATE_DIR` overrides
/// (tests use it).
pub fn state_dir() -> io::Result<PathBuf> {
    resolve(std::env::var_os("KAAVA_STATE_DIR"), std::env::var_os("LOCALAPPDATA"))
}

fn resolve(override_dir: Option<OsString>, local_app_data: Option<OsString>) -> io::Result<PathBuf> {
    if let Some(dir) = override_dir.filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    local_app_data
        .map(|d| PathBuf::from(d).join("Kaava"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn override_wins_over_local_app_data() {
        let got = resolve(Some(r"D:\state".into()), Some(r"C:\Users\me\AppData\Local".into())).unwrap();
        assert_eq!(got, PathBuf::from(r"D:\state"));
    }

    #[test]
    fn empty_override_counts_as_unset() {
        let got = resolve(Some("".into()), Some(r"C:\Users\me\AppData\Local".into())).unwrap();
        assert_eq!(got, PathBuf::from(r"C:\Users\me\AppData\Local\Kaava"));
    }

    #[test]
    fn missing_local_app_data_is_an_error() {
        assert!(resolve(None, None).is_err());
        assert!(resolve(Some("".into()), None).is_err());
    }
}
