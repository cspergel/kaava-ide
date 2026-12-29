//! What a Grok typed at a shell's prompt goes on with, by its arguments (`grok --help`, 2.0.31):
//! - an id: that conversation, a new one given its id included;
//! - a title, or the last one: the one conversation of its folder that was there before it and is written to
//!   after it started, so linked at its first sign of life. Two that fit are none.
//!
//! A fork is a new conversation, found as one. Read-only: these flags are compared with here, never built.

use std::{collections::HashSet, path::Path};

use super::sessions;
use crate::agents::codex::{
    fold_dir,
    rollout::{First, Meta},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wants {
    New,
    /// This one.
    Exact(String),
    /// One told by a title, or as the last.
    Picked,
}

/// What `args` (after the program) ask for.
pub fn wants(args: &[String]) -> Wants {
    let args: Vec<&str> = args.iter().flat_map(|a| if a.starts_with("--") { a.splitn(2, '=').collect() } else { vec![a.as_str()] }).collect();
    let at = |is: &dyn Fn(&str) -> bool| args.iter().position(|a| is(a));
    if at(&|a| a == "--fork").or_else(|| at(&|a| a == "--fork-session")).is_some() {
        return Wants::New;
    }
    let id = |i: usize| args.get(i + 1).map(|v| v.to_ascii_lowercase()).filter(|v| crate::state::records::is_uuid(v));
    if let Some(id) = at(&|a| a == "--session-id").or_else(|| at(&|a| a == "-s")).and_then(id) {
        return Wants::Exact(id);
    }
    match at(&|a| a == "--resume" || a == "-r") {
        Some(i) => id(i).map_or(Wants::Picked, Wants::Exact),
        None if at(&|a| a == "--continue" || a == "-c").is_some() => Wants::Picked,
        None => Wants::New,
    }
}

/// The conversation `wants` means for a Grok started at `since` (Unix ms) in folder `cwd`, if it can be told
/// now; `taken`: those other tabs are linked to.
pub fn find(home: &Path, wants: &Wants, cwd: &str, since: u64, taken: &HashSet<String>) -> Option<Meta> {
    let root = sessions::root(home);
    match wants {
        Wants::New => None,
        Wants::Exact(id) => match sessions::read(&root.join(id)).0 {
            First::Meta(m) => Some(m),
            _ => None,
        },
        Wants::Picked => {
            let folder = fold_dir(cwd);
            let mut fits = std::fs::read_dir(root).into_iter().flatten().flatten().filter_map(|e| match sessions::read(&e.path()) {
                (First::Meta(m), written) if m.interactive && written >= since && m.at_ms < since && fold_dir(&m.cwd) == folder && !taken.contains(&m.id) => Some(m),
                _ => None,
            });
            fits.next().filter(|_| fits.next().is_none())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::sessions::{SETTLE, tests::session};
    use super::*;
    use crate::agents::clock;

    const A: &str = "019ac3f2-7d4e-7a10-9b2c-3e5f6a7b8c9d";
    const B: &str = "019ac412-0b1c-7e22-8a3d-4c5e6f708192";

    #[test]
    fn the_arguments_say_what_is_gone_on_with() {
        let w = |s: &str| wants(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>());
        for new in ["", "fix the tests", "--model x", &format!("--fork {A}"), &format!("--resume {A} --fork-session"), "please --resumed"] {
            assert_eq!(w(new), Wants::New, "{new}");
        }
        for exact in [format!("--resume {A}"), format!("--resume={A}"), format!("-r {}", A.to_uppercase()), format!("--model x -s {A} go"), format!("--session-id={A}")] {
            assert_eq!(w(&exact), Wants::Exact(A.into()), "{exact}");
        }
        for picked in ["--resume", "-r my-title", "--continue", "-c", "--resume=my-title"] {
            assert_eq!(w(picked), Wants::Picked, "{picked}");
        }
    }

    #[test]
    fn a_picked_one_is_told_by_what_is_written_and_two_are_none() {
        let home = tempfile::tempdir().unwrap();
        let none = HashSet::new();
        let (cwd, other) = (r"C:\Work\Shop", r"C:\Work\Other");
        assert_eq!(find(home.path(), &Wants::Picked, cwd, 0, &none), None, "no folder");
        session(home.path(), A, cwd, 1, 1);
        session(home.path(), B, other, 1, u64::MAX);
        std::thread::sleep(SETTLE);
        let since = clock::now_ms() + 1;
        let id = |w: &Wants, taken: &HashSet<String>| find(home.path(), w, cwd, since, taken).map(|m| m.id);
        assert_eq!(id(&Wants::Picked, &none), None, "nothing written yet");
        assert_eq!(id(&Wants::Exact(A.into()), &none).as_deref(), Some(A), "an id needs no wait");
        session(home.path(), A, cwd, 1, since + 5);
        assert_eq!(id(&Wants::Picked, &none).as_deref(), Some(A));
        assert_eq!(id(&Wants::Picked, &HashSet::from([A.to_owned()])), None, "another tab's");
        assert_eq!(find(home.path(), &Wants::Picked, cwd, 1, &none), None, "one made after it started is not gone on with");
        session(home.path(), B, cwd, 1, since + 5);
        assert_eq!(id(&Wants::Picked, &none), None, "either");
    }
}
