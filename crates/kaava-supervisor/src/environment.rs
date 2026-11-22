//! Builds a new session's environment the way Windows Terminal does: fresh from the user's
//! profile (CreateEnvironmentBlock), not inherited from the supervisor process.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

pub type EnvVars = Vec<(OsString, OsString)>;

/// Parses a Windows environment block: UTF-16 `NAME=value\0` entries terminated by an extra `\0`.
/// Names may start with '=' (per-drive cwd entries), so the separator is the first '=' after index 0.
pub fn parse_env_block(block: &[u16]) -> EnvVars {
    let mut out = Vec::new();
    for entry in block.split(|&c| c == 0) {
        if entry.is_empty() {
            break;
        }
        let Some(eq) = entry.iter().skip(1).position(|&c| c == u16::from(b'=')).map(|p| p + 1) else {
            continue;
        };
        out.push((OsString::from_wide(&entry[..eq]), OsString::from_wide(&entry[eq + 1..])));
    }
    out
}

/// Case-insensitive lookup, matching Windows semantics.
pub fn get(env: &EnvVars, name: &str) -> Option<OsString> {
    env.iter()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

/// The current user's environment as Windows would give a freshly logged-on process.
pub fn user_environment() -> std::io::Result<EnvVars> {
    use core::ffi::c_void;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{TOKEN_DUPLICATE, TOKEN_QUERY},
        System::{
            Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    // SAFETY: standard Win32 calls; every handle/block is released on all paths, and the
    // block is read only up to its documented double-NUL terminator.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut block: *mut c_void = std::ptr::null_mut();
        let ok = CreateEnvironmentBlock(&mut block, token, 0);
        let err = std::io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(err);
        }
        let ptr = block as *const u16;
        let mut len = 0usize;
        while !(*ptr.add(len) == 0 && *ptr.add(len + 1) == 0) {
            len += 1;
        }
        let vars = parse_env_block(std::slice::from_raw_parts(ptr, len + 2));
        DestroyEnvironmentBlock(block);
        Ok(vars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(entries: &[&str]) -> Vec<u16> {
        let mut b: Vec<u16> = Vec::new();
        for e in entries {
            b.extend(e.encode_utf16());
            b.push(0);
        }
        b.push(0);
        b
    }

    fn pairs(v: &[(OsString, OsString)]) -> Vec<(String, String)> {
        v.iter().map(|(k, v)| (k.to_string_lossy().into(), v.to_string_lossy().into())).collect()
    }

    #[test]
    fn parses_entries_and_keeps_equals_signs_in_values() {
        let got = parse_env_block(&block(&["A=1", "OPTS=x=y", "=C:=C:\\work"]));
        assert_eq!(
            pairs(&got),
            vec![
                ("A".into(), "1".into()),
                ("OPTS".into(), "x=y".into()),
                ("=C:".into(), "C:\\work".into()),
            ]
        );
    }

    #[test]
    fn empty_block_has_no_entries() {
        assert!(parse_env_block(&[0, 0]).is_empty());
    }

    #[test]
    fn lookup_is_case_insensitive_like_windows() {
        let env = parse_env_block(&block(&["Path=C:\\bin"]));
        assert_eq!(get(&env, "PATH"), Some(OsString::from("C:\\bin")));
        assert_eq!(get(&env, "PATHEXT"), None);
    }
}
