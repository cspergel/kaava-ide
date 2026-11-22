use std::process::Command;

use kaava_supervisor::environment::{get, user_environment};

#[test]
fn session_environment_comes_from_the_profile_not_this_process() {
    let env = user_environment().expect("CreateEnvironmentBlock");
    // cargo sets this for the test process; a fresh profile environment must not contain it.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    assert_eq!(get(&env, "CARGO_MANIFEST_DIR"), None, "process-only variable leaked into session env");
    // Same user, so the profile directory must match.
    assert_eq!(get(&env, "USERPROFILE"), std::env::var_os("USERPROFILE"));
}

#[test]
fn session_path_contains_the_users_registry_path_entries() {
    let env = user_environment().unwrap();
    let path = get(&env, "PATH").expect("PATH present").to_string_lossy().to_lowercase();
    // Independent source: ask .NET for the user-scope PATH stored in the registry.
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "[Environment]::GetEnvironmentVariable('Path','User')"])
        .output()
        .unwrap();
    assert!(out.status.success(), "powershell failed: {}", String::from_utf8_lossy(&out.stderr));
    let user_path = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
    let mut checked = 0;
    for entry in user_path.split(';').filter(|e| !e.is_empty() && !e.contains('%')) {
        assert!(path.contains(entry.trim_end_matches('\\')), "PATH is missing user entry {entry:?}");
        checked += 1;
    }
    // Guard against a vacuous pass (e.g. the query printed nothing). Assumes the dev profile
    // has at least one user-scope PATH entry (npm, cargo and Claude installers all add one).
    assert!(checked > 0, "no user-scope PATH entries to compare; registry query returned {user_path:?}");
}
