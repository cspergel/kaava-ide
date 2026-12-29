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

// ---- Launch profiles (the adapters plan, Part B, Task B1; AP5, AP6) ----

/// A key's value from the key store, zeroed when dropped. Never printed: its `Debug` names
/// nothing of it.
pub struct SecretValue(String);

impl SecretValue {
    pub fn new(value: String) -> Self {
        SecretValue(value)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for SecretValue {
    fn drop(&mut self) {
        zero_string(&mut self.0);
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue(..)")
    }
}

/// Zeroes `s`'s bytes in place (volatile, so it is not optimized out), leaving it empty.
pub fn zero_string(s: &mut String) {
    // SAFETY: zeroes are valid UTF-8, and the string is cleared right after.
    let bytes = unsafe { s.as_mut_vec() };
    zero_bytes(bytes);
    s.clear();
}

/// Zeroes `b` in place, volatile.
pub fn zero_bytes(b: &mut [u8]) {
    for x in b.iter_mut() {
        // SAFETY: a plain write through a valid reference.
        unsafe { std::ptr::write_volatile(x, 0) };
    }
}

/// Zeroes an environment's values in place (its names stay), so a key that was in it is not left
/// in freed memory. `OsString`'s own buffer is taken out and zeroed: no copy is made.
pub fn zero_env(env: &mut EnvVars) {
    for (_, v) in env.iter_mut() {
        let mut bytes = std::mem::take(v).into_encoded_bytes();
        zero_bytes(&mut bytes);
    }
}

/// Where a spawn gets a profile's keys: the key store (`state::secrets`), or a stand-in in tests.
pub trait Unseal {
    fn unseal(&self, id: i64) -> Result<SecretValue, UnsealError>;
}

/// Why a key did not unseal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsealError {
    /// Not in the key store (deleted, or never set).
    Missing,
    /// DPAPI would not unwrap it: another Windows sign-in, or a reset password.
    Unreadable,
}

/// No key store: every key is missing (a supervisor without a state database).
pub struct NoSecrets;

impl Unseal for NoSecrets {
    fn unseal(&self, _: i64) -> Result<SecretValue, UnsealError> {
        Err(UnsealError::Missing)
    }
}

/// Why a tab was not started with its profile. It is never started without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// "OpenRouter's key is missing".
    MissingKey { profile: String },
    /// "OpenRouter's key can't be read on this sign-in".
    Unreadable { profile: String },
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyError::MissingKey { profile } => write!(f, "{profile}'s key is missing: set it again in Customize → Profiles"),
            ApplyError::Unreadable { profile } => write!(f, "{profile}'s key can't be read on this sign-in: set it again in Customize → Profiles"),
        }
    }
}

/// A tab's environment with its profile applied, and the keys it holds (for the redactor, while
/// the tab runs).
pub struct Applied {
    pub env: EnvVars,
    pub secrets: Vec<SecretValue>,
}

/// The merge (AP6): the user's fresh environment `user`, then the profile's `unset`, then its
/// `set`, names compared without case as Windows does; each set name replaces every entry of that
/// name. With no profile ("Your environment") `user` comes back exactly as it was given (P2).
/// `TERM_PROGRAM` and the like are still set by `pty.rs` afterwards, as for every tab. A key that
/// does not unseal refuses the whole spawn, naming the profile: the agent never starts without
/// it. Pure apart from `secrets`.
pub fn apply(mut user: EnvVars, profile: Option<&kaava_ipc::Profile>, secrets: &dyn Unseal) -> Result<Applied, ApplyError> {
    let Some(p) = profile else {
        return Ok(Applied { env: user, secrets: Vec::new() });
    };
    // Every key first: nothing is merged for a spawn that will be refused.
    let mut values = Vec::with_capacity(p.set.len());
    let mut held = Vec::new();
    for v in &p.set {
        let value = match (&v.value, v.secret_id) {
            (_, Some(id)) => {
                let s = secrets.unseal(id).map_err(|e| match e {
                    UnsealError::Missing => ApplyError::MissingKey { profile: p.name.clone() },
                    UnsealError::Unreadable => ApplyError::Unreadable { profile: p.name.clone() },
                })?;
                let os = OsString::from(s.as_str());
                held.push(s);
                os
            }
            (Some(plain), None) => OsString::from(plain),
            (None, None) => OsString::new(),
        };
        values.push((OsString::from(&v.name), value));
    }
    let named = |k: &OsString, name: &str| k.to_string_lossy().eq_ignore_ascii_case(name);
    let removed = |k: &OsString| p.unset.iter().any(|n| named(k, n)) || p.set.iter().any(|v| named(k, &v.name));
    let mut gone: Vec<(OsString, OsString)> = Vec::new();
    user.retain_mut(|(k, v)| {
        if removed(k) {
            gone.push((std::mem::take(k), std::mem::take(v)));
            false
        } else {
            true
        }
    });
    // A user's own value that the profile replaced may be a key too: not left in freed memory.
    zero_env(&mut gone);
    user.extend(values);
    Ok(Applied { env: user, secrets: held })
}

/// The names a profile may not set or remove: a mistake there breaks every program the tab starts
/// (§2.4), or the terminal sets them itself (`pty.rs`), or they are Kaava's own (`KAAVA_*`, which
/// pick the programs a tab runs: a profile changes the environment only).
const RESERVED: &[&str] = &["PATH", "PATHEXT", "SystemRoot", "ComSpec", "USERPROFILE", "TEMP", "TMP", "TERM_PROGRAM", "TERM_PROGRAM_VERSION", "COLORTERM"];

fn reserved(name: &str) -> bool {
    RESERVED.iter().any(|r| r.eq_ignore_ascii_case(name)) || name.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("KAAVA_"))
}

/// A Windows environment variable name, as a profile may use it: 1 to
/// [`kaava_ipc::profiles::MAX_NAME_BYTES`] bytes, no `=`, no control character, no space at
/// either end.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= kaava_ipc::profiles::MAX_NAME_BYTES && !name.contains('=') && !name.chars().any(char::is_control) && name.trim() == name
}

/// The host of a URL's text (`https://Host:443/x` → `host`), lowercased; `None` if it names none.
fn url_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host.starts_with('[') { host.split(']').next().map(|h| &h[1..]) } else { host.split(':').next() }?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// Whether `host` is Anthropic's own (`anthropic.com` or under it).
fn anthropic_host(host: &str) -> bool {
    host == "anthropic.com" || host.ends_with(".anthropic.com")
}

/// Checks a profile before it is saved (§2.4: validation, not probing; nothing is sent anywhere).
/// `key_exists` says whether a key id is in the key store. The refusal and a sentence for the user,
/// which names variables but never a value.
pub fn validate(p: &kaava_ipc::Profile, key_exists: &dyn Fn(i64) -> bool) -> Result<(), (kaava_ipc::ProfileRefusal, String)> {
    use kaava_ipc::{ProfileRefusal as R, profiles as limits};
    let name = p.name.trim();
    if name.is_empty() || name.len() > limits::MAX_NAME_BYTES || name.chars().any(char::is_control) {
        return Err((R::BadName, "a profile needs a name of 1 to 128 characters".into()));
    }
    // An agent with an adapter, one of the templates' others, or any tab.
    if crate::agents::adapter(&p.agent).is_none() && !matches!(p.agent.as_str(), "qwen" | "opencode" | "shell") {
        return Err((R::BadName, format!("unknown agent {:?}", p.agent)));
    }
    // A shell profile's command, folder, icon and colour (kaava_ipc::shell): a shell profile's only.
    if let Some(shell) = &p.shell {
        if p.agent != "shell" {
            return Err((R::BadValue, "only a profile for any tab (shell) runs a command".into()));
        }
        kaava_ipc::shell::check_spec(shell).map_err(|m| (R::BadValue, m))?;
    }
    if p.set.len() + p.unset.len() > limits::MAX_PROFILE_VARS {
        return Err((R::TooMany, format!("a profile sets and removes at most {} variables", limits::MAX_PROFILE_VARS)));
    }
    let mut seen: Vec<String> = Vec::new();
    for n in p.set.iter().map(|v| v.name.as_str()).chain(p.unset.iter().map(String::as_str)) {
        if !valid_name(n) {
            return Err((R::BadName, format!("{n:?} is not a Windows variable name")));
        }
        if reserved(n) {
            return Err((R::Reserved, format!("{n} can't be set or removed by a profile")));
        }
        let folded = n.to_ascii_lowercase();
        if seen.contains(&folded) {
            return Err((R::BadName, format!("{n} is named twice")));
        }
        seen.push(folded);
    }
    for v in &p.set {
        match (&v.value, v.secret_id) {
            (Some(_), Some(_)) | (None, None) => return Err((R::BadValue, format!("{} needs a value or a key, not both", v.name))),
            (Some(value), None) if value.len() > limits::MAX_VALUE_BYTES || value.contains('\0') => {
                return Err((R::BadValue, format!("{}'s value is too long or holds a NUL", v.name)));
            }
            (None, Some(id)) if !key_exists(id) => return Err((R::MissingKey, format!("the key for {} is not in the key store", v.name))),
            _ => {}
        }
    }
    // AC §3.1: ANTHROPIC_BASE_URL alone keeps the subscription sign-in, and sends it to that host.
    let set = |n: &str| p.set.iter().find(|v| v.name.eq_ignore_ascii_case(n));
    if let Some(url) = set("ANTHROPIC_BASE_URL") {
        let host = url.value.as_deref().and_then(url_host);
        let token = set("ANTHROPIC_AUTH_TOKEN").or_else(|| set("ANTHROPIC_API_KEY")).is_some();
        if !host.as_deref().is_some_and(anthropic_host) && !token {
            return Err((R::SignInToHost, "Claude would send your Claude sign-in to this host: set ANTHROPIC_AUTH_TOKEN too".into()));
        }
    }
    Ok(())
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

    // ---- profiles (Task B1) ----

    use kaava_ipc::{Profile, ProfileRefusal, ProfileVar};

    fn profile(set: Vec<ProfileVar>, unset: &[&str]) -> Profile {
        Profile { id: "p1".into(), name: "OpenRouter".into(), agent: "claude".into(), set, unset: unset.iter().map(|s| s.to_string()).collect(), used_by: 0, overridden: vec![], shell: None }
    }

    fn user() -> EnvVars {
        parse_env_block(&block(&["Path=C:\\bin", "ANTHROPIC_API_KEY=sk-user", "Anthropic_Base_Url=https://old", "HOME_THING=1"]))
    }

    /// Keys 1 and 2 exist; 3 won't unwrap on this sign-in; anything else is missing.
    struct Keys;
    impl Unseal for Keys {
        fn unseal(&self, id: i64) -> Result<SecretValue, UnsealError> {
            match id {
                1 => Ok(SecretValue::new("sk-or-MARKER".into())),
                2 => Ok(SecretValue::new("second".into())),
                3 => Err(UnsealError::Unreadable),
                _ => Err(UnsealError::Missing),
            }
        }
    }

    #[test]
    fn your_environment_returns_the_block_exactly_as_given() {
        let applied = apply(user(), None, &Keys).unwrap();
        assert_eq!(applied.env, user(), "the default profile changed the environment");
        assert!(applied.secrets.is_empty());
        // An empty environment stays empty: nothing (TERM_PROGRAM or any other) is added here.
        assert!(apply(Vec::new(), None, &Keys).unwrap().env.is_empty());
    }

    #[test]
    fn set_replaces_every_entry_of_its_name_without_case_and_unset_removes() {
        let p = profile(vec![ProfileVar::plain("ANTHROPIC_BASE_URL", "https://openrouter.ai/api"), ProfileVar::secret("ANTHROPIC_AUTH_TOKEN", 1)], &["anthropic_api_key"]);
        let mut env = user();
        env.push(("anthropic_base_url".into(), "a second spelling".into()));
        let applied = apply(env, Some(&p), &Keys).unwrap();
        let got = pairs(&applied.env);
        assert_eq!(
            got,
            vec![
                ("Path".into(), "C:\\bin".into()),
                ("HOME_THING".into(), "1".into()),
                ("ANTHROPIC_BASE_URL".into(), "https://openrouter.ai/api".into()),
                ("ANTHROPIC_AUTH_TOKEN".into(), "sk-or-MARKER".into()),
            ]
        );
        assert_eq!(applied.secrets.iter().map(SecretValue::as_str).collect::<Vec<_>>(), ["sk-or-MARKER"], "the redactor must hold the key the tab got");
    }

    #[test]
    fn a_name_the_user_lacks_is_added_and_removing_one_absent_is_nothing() {
        let p = profile(vec![ProfileVar::plain("AWS_REGION", "us-east-1")], &["NOT_THERE"]);
        let got = apply(user(), Some(&p), &Keys).unwrap().env;
        assert_eq!(got.len(), user().len() + 1);
        assert_eq!(get(&got, "aws_region"), Some(OsString::from("us-east-1")));
    }

    #[test]
    fn a_key_that_does_not_unseal_refuses_the_spawn_naming_the_profile() {
        let missing = profile(vec![ProfileVar::plain("A", "1"), ProfileVar::secret("ANTHROPIC_AUTH_TOKEN", 9)], &[]);
        let err = apply(user(), Some(&missing), &Keys).err().unwrap();
        assert_eq!(err, ApplyError::MissingKey { profile: "OpenRouter".into() });
        assert!(err.to_string().starts_with("OpenRouter's key is missing"), "{err}");
        let other_sign_in = profile(vec![ProfileVar::secret("ANTHROPIC_AUTH_TOKEN", 3)], &[]);
        let err = apply(user(), Some(&other_sign_in), &Keys).err().unwrap();
        assert!(err.to_string().contains("can't be read on this sign-in"), "{err}");
        assert!(apply(user(), Some(&missing), &NoSecrets).is_err(), "no key store: never started without its key");
    }

    #[test]
    fn zeroing_an_environment_leaves_its_names_and_no_values() {
        let mut env = user();
        zero_env(&mut env);
        assert!(env.iter().all(|(k, v)| !k.is_empty() && v.is_empty()));
        let mut s = String::from("sk-or-MARKER");
        zero_string(&mut s);
        assert!(s.is_empty());
        assert_eq!(format!("{:?}", SecretValue::new("sk-or-MARKER".into())), "SecretValue(..)");
    }

    fn refusal(p: &Profile) -> Option<ProfileRefusal> {
        validate(p, &|id| id == 1).err().map(|(r, msg)| {
            assert!(!msg.contains("sk-") && !msg.contains("https://"), "a refusal names a value: {msg}");
            r
        })
    }

    #[test]
    fn validation_refuses_bad_reserved_and_twice_named_variables() {
        let ok = profile(vec![ProfileVar::plain("ANTHROPIC_BASE_URL", "https://openrouter.ai/api"), ProfileVar::secret("ANTHROPIC_AUTH_TOKEN", 1)], &["ANTHROPIC_API_KEY"]);
        assert_eq!(refusal(&ok), None);
        // `ProgramFiles(x86)` is a real Windows name: brackets are allowed.
        assert_eq!(refusal(&profile(vec![ProfileVar::plain("ProgramFiles(x86)", "x")], &[])), None);
        for bad in ["", "A=B", " A", "A\nB", &"N".repeat(129)] {
            assert_eq!(refusal(&profile(vec![ProfileVar::plain(bad, "x")], &[])), Some(ProfileRefusal::BadName), "{bad:?}");
        }
        assert_eq!(refusal(&profile(vec![ProfileVar::plain(&"N".repeat(128), "x")], &[])), None, "128 bytes is allowed");
        for reserved in ["PATH", "path", "PathExt", "SYSTEMROOT", "ComSpec", "USERPROFILE", "TEMP", "tmp", "TERM_PROGRAM", "kaava_claude_path"] {
            assert_eq!(refusal(&profile(vec![], &[reserved])), Some(ProfileRefusal::Reserved), "{reserved}");
        }
        assert_eq!(refusal(&profile(vec![ProfileVar::plain("A", "1"), ProfileVar::plain("a", "2")], &[])), Some(ProfileRefusal::BadName), "twice, case aside");
        assert_eq!(refusal(&profile(vec![ProfileVar::plain("A", "1")], &["A"])), Some(ProfileRefusal::BadName), "set and removed");
        assert_eq!(refusal(&profile(vec![ProfileVar::secret("K", 2)], &[])), Some(ProfileRefusal::MissingKey));
        assert_eq!(refusal(&profile(vec![ProfileVar { name: "K".into(), value: Some("v".into()), secret_id: Some(1) }], &[])), Some(ProfileRefusal::BadValue));
        assert_eq!(refusal(&profile(vec![ProfileVar::plain("K", "a\0b")], &[])), Some(ProfileRefusal::BadValue));
        let mut many = profile(vec![], &[]);
        many.unset = (0..65).map(|i| format!("V{i}")).collect();
        assert_eq!(refusal(&many), Some(ProfileRefusal::TooMany));
        many.unset.truncate(64);
        assert_eq!(refusal(&many), None, "64 is allowed");
    }

    #[test]
    fn a_base_url_to_another_host_needs_a_token() {
        let url = |u: &str| ProfileVar::plain("ANTHROPIC_BASE_URL", u);
        for host in ["https://openrouter.ai/api", "http://localhost:11434", "https://api.deepseek.com/anthropic", "https://evil.example/anthropic.com", "https://anthropic.com.evil.example", "https://user@x.example"] {
            assert_eq!(refusal(&profile(vec![url(host)], &[])), Some(ProfileRefusal::SignInToHost), "{host}");
        }
        assert_eq!(refusal(&profile(vec![url("https://openrouter.ai/api"), ProfileVar::plain("ANTHROPIC_AUTH_TOKEN", "ollama")], &[])), None);
        assert_eq!(refusal(&profile(vec![url("https://API.anthropic.com:443/"), ProfileVar::plain("X", "1")], &[])), None, "Anthropic's own host");
        assert_eq!(url_host("https://[::1]:8080/x").as_deref(), Some("::1"));
    }
}
