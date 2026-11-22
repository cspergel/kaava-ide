use std::{collections::HashSet, process::Command};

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

/// PATH entries normalized for comparison: lowercased, trailing `\` trimmed, empties dropped.
fn path_entries(path: &str) -> HashSet<String> {
    path.split(';')
        .map(|e| e.trim().trim_end_matches('\\').to_lowercase())
        .filter(|e| !e.is_empty())
        .collect()
}

#[test]
fn session_path_omits_cargos_injected_entries() {
    let env = user_environment().unwrap();
    let session = path_entries(&get(&env, "PATH").expect("PATH present").to_string_lossy());
    let process = std::env::var_os("PATH").unwrap_or_default();
    let injected: Vec<String> = path_entries(&process.to_string_lossy())
        .into_iter()
        // Cargo prepends its output dir for dylib lookup: `target\debug\deps` (classic layout) or
        // `target\debug` (build-dir layout, what this workspace gets).
        .filter(|e| e.ends_with(r"\target\debug\deps") || e.ends_with(r"\target\debug"))
        .collect();
    for entry in &injected {
        assert!(!session.contains(entry), "process-only PATH entry {entry:?} leaked into session PATH");
    }
}

#[test]
fn session_path_contains_the_users_registry_path_entries() {
    let env = user_environment().unwrap();
    let path = path_entries(&get(&env, "PATH").expect("PATH present").to_string_lossy());
    // Independent source: ask .NET for the user-scope PATH stored in the registry.
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "[Environment]::GetEnvironmentVariable('Path','User')"])
        .output()
        .unwrap();
    assert!(out.status.success(), "powershell failed: {}", String::from_utf8_lossy(&out.stderr));
    let user_path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let mut checked = 0;
    for entry in path_entries(&user_path).into_iter().filter(|e| !e.contains('%')) {
        assert!(path.contains(&entry), "PATH is missing user entry {entry:?}");
        checked += 1;
    }
    // Guard against a vacuous pass (e.g. the query printed nothing). Assumes the dev profile
    // has at least one user-scope PATH entry (npm, cargo and Claude installers all add one).
    assert!(checked > 0, "no user-scope PATH entries to compare; registry query returned {user_path:?}");
}
