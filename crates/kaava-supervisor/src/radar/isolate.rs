//! "Isolate this session" (docs/plans/2026-11-27-collision-radar.md, Task 7; CR7): the checks, the
//! rung, the prompt, and the evidence. Pure: the session manager reads the facts, asks here, and
//! acts (`SessionManager::isolate_check`, `isolate`).
//!
//! **CR7's ladder,** best proven rung first, each keeping the conversation's history:
//! 1. Claude moves itself (`EnterWorktree`): **off** ([`RUNGS`]), until the recording H-X1 shows it.
//! 2. End, then `claude --worktree <name> --resume <id>`: **off**, the same.
//! 3. **A fresh isolated session handed the brief:** `claude --worktree <name>` (built only in
//!    `agents/claude/worktree.rs`), started beside the old one, whose first prompt, editable in the
//!    preview and sent only on the user's click, is made from the recovery brief ([`prompt`]). The
//!    old session is left as it is: the user may Interrupt it or close it, never Kaava.
//!
//! **Kaava runs no mutating git command and changes no file here.** The new session carries the old
//! one's uncommitted edits itself, through the prompt. The worktree is Claude Code's own.
//!
//! **Confirmed by evidence, never by assumption** ([`Evidence`]): the new tab's link names a folder
//! inside its worktree. Until then the client hears `isolate_pending`, never `isolated`.
//!
//! **Adding rungs 1 and 2** (after H-X1): set its flag in [`RUNGS`], give [`choose`] its
//! precondition (rung 2: the session settled Idle and Phase 1's Resume checks passing), and give
//! `SessionManager::isolate` its arm: rung 1 types [`prompt`]'s move text into the old session
//! through the composer (MC2) and watches its `worktree-state` record and pid file's `cwd`; rung 2
//! ends the old process as a close would, then starts `worktree::args` with `resume::args` (the
//! parity guard allows that pair only from here) and holds the prompt for the new tab's Idle.

use std::path::Path;

use kaava_ipc::{IsolateFile, IsolatePending, IsolateRefusal, IsolateRung, LinkState, Program, SessionId};

use crate::agents::claude::{brief, worktree};

/// Which rungs above the always-on rung 3 are proven (H-X1 not recorded: none).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rungs {
    pub enter_worktree: bool,
    pub resume_in_worktree: bool,
}

/// Today's ladder: rung 3 only.
pub const RUNGS: Rungs = Rungs { enter_worktree: false, resume_in_worktree: false };

/// What the checks read of a session (under the session manager's locks, then released).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    pub program: Program,
    pub alive: bool,
    /// Its link's state and conversation, if it has one.
    pub link: Option<LinkState>,
    pub conversation: Option<String>,
    /// Started with `--worktree` (its own copy already).
    pub isolated: bool,
    /// Settled Idle (rung 2's precondition, when it is enabled).
    pub idle: bool,
}

/// The checks every rung needs (§2.4, 1): a live, linked Claude tab not isolated yet. The folder's
/// own checks (a repository, not synced or networked, a short enough root) are `worktree::plan`'s,
/// mapped by [`refused`].
pub fn check(f: &Facts) -> Result<(), IsolateRefusal> {
    if !crate::agents::for_program(f.program).is_some_and(|a| a.caps().isolate) {
        return Err(IsolateRefusal::NotClaude);
    }
    if !f.alive {
        return Err(IsolateRefusal::Ended);
    }
    if f.link != Some(LinkState::Linked) || f.conversation.is_none() {
        return Err(IsolateRefusal::NotLinked);
    }
    if f.isolated {
        return Err(IsolateRefusal::Isolated);
    }
    Ok(())
}

/// The best rung `rungs` allows for a session with these facts (after [`check`]).
pub fn choose(rungs: Rungs, f: &Facts) -> Option<IsolateRung> {
    if rungs.enter_worktree {
        return Some(IsolateRung::EnterWorktree);
    }
    if rungs.resume_in_worktree && f.idle {
        return Some(IsolateRung::ResumeInWorktree);
    }
    Some(IsolateRung::FreshWithBrief)
}

/// `worktree::plan`'s refusal as the wire's.
pub fn refused(r: &worktree::Refused) -> IsolateRefusal {
    match r {
        worktree::Refused::NotARepo => IsolateRefusal::NotARepo,
        worktree::Refused::Network => IsolateRefusal::Network,
        worktree::Refused::Synced(_) => IsolateRefusal::Synced,
        worktree::Refused::TooLong(_) => IsolateRefusal::TooLong,
        worktree::Refused::NoName => IsolateRefusal::NoName,
    }
}

/// The most files the prompt names (the rest are counted).
pub const PROMPT_FILES: usize = 20;

/// What [`prompt`] is made of.
#[derive(Clone)]
pub struct PromptFacts<'a> {
    /// The old session's short name ("S03").
    pub from: &'a str,
    /// The shared copy's folder, where the old session works.
    pub shared: &'a str,
    pub name: &'a str,
    pub branch: &'a str,
    /// The brief's last prompt (already capped at `brief::TEXT_CAP`).
    pub last_prompt: Option<&'a str>,
    /// The old session's uncommitted files, from the radar's index and the last status.
    pub files: &'a [IsolateFile],
    /// Short names of the sessions in `also_by`.
    pub name_of: &'a dyn Fn(SessionId) -> String,
}

/// Rung 3's first prompt for the new session, made from the brief (DESIGN row 17): where it is, what
/// the old session was asked last, which of its files are uncommitted in the shared copy, and how to
/// carry them. Text only: no transcript text beyond the brief's caps, no control character but a
/// newline (the composer's paste refuses others), at most [`PROMPT_FILES`] files. The user edits it
/// in the preview, and the edited text is what is sent.
pub fn prompt(p: &PromptFacts<'_>) -> String {
    let mut out = format!(
        "You're continuing the work of another Claude Code session ({}), which works in the shared copy at {}. You are in your own git worktree, {}, on branch {}: edit only files inside it.",
        p.from,
        clean(p.shared, brief::PATH_CAP),
        p.name,
        p.branch
    );
    if let Some(last) = p.last_prompt.map(|t| clean(t, brief::TEXT_CAP)).filter(|t| !t.trim().is_empty()) {
        out.push_str(&format!("\n\nIts last request was:\n{last}"));
    }
    if p.files.is_empty() {
        out.push_str(&format!("\n\n{} has no uncommitted edits Kaava saw. Pick up the request from here.", p.from));
    } else {
        out.push_str("\n\nIts uncommitted edits in the shared copy are in these files:");
        for f in p.files.iter().take(PROMPT_FILES) {
            let also = if f.also_by.is_empty() { String::new() } else { format!(" (also edited by {})", f.also_by.iter().map(|s| (p.name_of)(*s)).collect::<Vec<_>>().join(", ")) };
            out.push_str(&format!("\n- {}{also}", clean(&f.path, brief::PATH_CAP)));
        }
        if p.files.len() > PROMPT_FILES {
            out.push_str(&format!("\n- and {} more", p.files.len() - PROMPT_FILES));
        }
        out.push_str(&format!(
            "\n\nBring {}'s changes to these files into your worktree: read them in the shared copy and make the same changes here. Don't edit, commit or revert anything in the shared copy. Then carry on with the request.",
            p.from
        ));
    }
    out
}

/// `s` with every control character but a newline made a space (a tab too: it stays a paste), and
/// at most `cap` characters.
fn clean(s: &str, cap: usize) -> String {
    brief::cap(&s.chars().map(|c| if c.is_control() && c != '\n' { ' ' } else { c }).collect::<String>(), cap)
}

/// What the new tab's link says of the move (§2.4, 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// Linked in a folder inside its worktree: isolated.
    Isolated,
    /// Not shown yet, and why.
    Pending(IsolatePending),
}

/// The new tab's link, against its worktree's folder `folder`: linked with a `cwd` inside it is the
/// evidence (compared as Windows does, case-insensitive, either separator).
pub fn evidence(link: LinkState, cwd: Option<&str>, folder: &Path) -> Evidence {
    match link {
        // A state this build doesn't know (never its own) is no evidence.
        LinkState::NotLinked | LinkState::Unknown => Evidence::Pending(IsolatePending::NotLinked),
        LinkState::Pending => Evidence::Pending(IsolatePending::Starting),
        LinkState::Linked => match cwd {
            Some(c) if inside(Path::new(c), folder) => Evidence::Isolated,
            Some(_) => Evidence::Pending(IsolatePending::Elsewhere),
            None => Evidence::Pending(IsolatePending::Starting),
        },
    }
}

/// `path` is `folder` or under it, by Windows' rules (the radar's own fold).
fn inside(path: &Path, folder: &Path) -> bool {
    let (p, f) = (crate::repo::fold(path), crate::repo::fold(folder));
    let f = f.trim_end_matches(['\\', '/']);
    p == f || p.strip_prefix(f).is_some_and(|rest| rest.starts_with(['\\', '/']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked() -> Facts {
        Facts { program: Program::Claude, alive: true, link: Some(LinkState::Linked), conversation: Some("c0ffee00-0000-4000-8000-000000000000".into()), isolated: false, idle: false }
    }

    /// X7: each refusal named; a live linked Claude tab not isolated passes.
    #[test]
    fn only_a_live_linked_claude_tab_not_yet_isolated_is_isolated() {
        assert_eq!(check(&linked()), Ok(()));
        let cases = [
            ("a shell", Facts { program: Program::Shell, ..linked() }, IsolateRefusal::NotClaude),
            ("ended", Facts { alive: false, ..linked() }, IsolateRefusal::Ended),
            ("link pending", Facts { link: Some(LinkState::Pending), ..linked() }, IsolateRefusal::NotLinked),
            ("not linked", Facts { link: Some(LinkState::NotLinked), ..linked() }, IsolateRefusal::NotLinked),
            ("no link", Facts { link: None, ..linked() }, IsolateRefusal::NotLinked),
            ("linked, no conversation", Facts { conversation: None, ..linked() }, IsolateRefusal::NotLinked),
            ("isolated already", Facts { isolated: true, ..linked() }, IsolateRefusal::Isolated),
        ];
        for (what, f, want) in cases {
            assert_eq!(check(&f), Err(want), "{what}");
        }
        assert_eq!(refused(&worktree::Refused::NotARepo), IsolateRefusal::NotARepo);
        assert_eq!(refused(&worktree::Refused::Synced("OneDrive")), IsolateRefusal::Synced);
        assert_eq!(refused(&worktree::Refused::TooLong(201)), IsolateRefusal::TooLong);
        assert_eq!(refused(&worktree::Refused::Network), IsolateRefusal::Network);
        assert_eq!(refused(&worktree::Refused::NoName), IsolateRefusal::NoName);
    }

    /// Today's ladder is rung 3 whatever the state; the other rungs need their flag (H-X1), and
    /// rung 2 an Idle session too.
    #[test]
    fn the_ladder_is_rung_3_until_a_recording_enables_more() {
        assert_eq!(RUNGS, Rungs { enter_worktree: false, resume_in_worktree: false });
        for idle in [false, true] {
            assert_eq!(choose(RUNGS, &Facts { idle, ..linked() }), Some(IsolateRung::FreshWithBrief));
        }
        let two = Rungs { enter_worktree: false, resume_in_worktree: true };
        assert_eq!(choose(two, &Facts { idle: false, ..linked() }), Some(IsolateRung::FreshWithBrief), "rung 2 needs Idle");
        assert_eq!(choose(two, &Facts { idle: true, ..linked() }), Some(IsolateRung::ResumeInWorktree));
        assert_eq!(choose(Rungs { enter_worktree: true, resume_in_worktree: true }, &linked()), Some(IsolateRung::EnterWorktree));
    }

    fn files(n: usize) -> Vec<IsolateFile> {
        (0..n).map(|i| IsolateFile { path: format!("C:\\Repo\\src\\f{i}.rs"), also_by: if i == 0 { vec![2] } else { vec![] } }).collect()
    }

    fn facts<'a>(files: &'a [IsolateFile], last: Option<&'a str>, name_of: &'a dyn Fn(SessionId) -> String) -> PromptFacts<'a> {
        PromptFacts { from: "S03", shared: "C:\\Repo", name: "kaava-s03", branch: "worktree-kaava-s03", last_prompt: last, files, name_of }
    }

    /// The prompt names where it is, the last request, each uncommitted file (who else edited it),
    /// and asks it to carry the edits and leave the shared copy alone.
    #[test]
    fn the_prompt_is_made_from_the_brief_and_the_files() {
        let name_of = |s: SessionId| format!("S{s:02}");
        let fs = files(2);
        let p = prompt(&facts(&fs, Some("add offline reading"), &name_of));
        assert_eq!(
            p,
            "You're continuing the work of another Claude Code session (S03), which works in the shared copy at C:\\Repo. You are in your own git worktree, kaava-s03, on branch worktree-kaava-s03: edit only files inside it.\n\nIts last request was:\nadd offline reading\n\nIts uncommitted edits in the shared copy are in these files:\n- C:\\Repo\\src\\f0.rs (also edited by S02)\n- C:\\Repo\\src\\f1.rs\n\nBring S03's changes to these files into your worktree: read them in the shared copy and make the same changes here. Don't edit, commit or revert anything in the shared copy. Then carry on with the request."
        );
        assert!(crate::compose::paste(&p).is_ok(), "the composer refuses the prompt");
        let none = prompt(&facts(&[], None, &name_of));
        assert!(none.ends_with("S03 has no uncommitted edits Kaava saw. Pick up the request from here.") && !none.contains("last request"), "{none}");
    }

    /// Bounded: the last request at the brief's cap, at most 20 files (then a count), and no
    /// control character but newlines, so the paste is never refused.
    #[test]
    fn the_prompt_holds_no_more_than_the_briefs_caps() {
        let name_of = |s: SessionId| format!("S{s:02}");
        let long = format!("go\x1b[201~rm -rf /\x07\t{}", "x".repeat(brief::TEXT_CAP * 2));
        let at_cap = files(PROMPT_FILES);
        let over = files(PROMPT_FILES + 1);
        let p = prompt(&facts(&over, Some(&long), &name_of));
        assert!(crate::compose::paste(&p).is_ok(), "a control character got through");
        assert!(!p.contains('\x1b') && !p.contains('\x07'));
        let last = p.split("Its last request was:\n").nth(1).unwrap().split("\n\n").next().unwrap();
        let kept = last.trim_end_matches('…').chars().count();
        assert!(last.ends_with('…') && kept <= brief::TEXT_CAP, "{kept} characters of the transcript");
        assert_eq!(p.matches("\n- C:").count(), PROMPT_FILES);
        assert!(p.contains("\n- and 1 more"));
        let p = prompt(&facts(&at_cap, None, &name_of));
        assert_eq!((p.matches("\n- C:").count(), p.contains("more")), (PROMPT_FILES, false), "the boundary: 20 files, no count");
    }

    /// §2.4, 4: only a link inside the worktree is the evidence; anything else is pending, why named.
    #[test]
    fn only_a_link_inside_its_worktree_confirms_the_move() {
        let wt = Path::new(r"C:\Repo\.claude\worktrees\kaava-s03");
        assert_eq!(evidence(LinkState::Linked, Some(r"C:\Repo\.claude\worktrees\kaava-s03"), wt), Evidence::Isolated);
        assert_eq!(evidence(LinkState::Linked, Some(r"c:/repo/.claude/worktrees/KAAVA-S03/src"), wt), Evidence::Isolated, "case and separators");
        assert_eq!(evidence(LinkState::Linked, Some(r"C:\Repo"), wt), Evidence::Pending(IsolatePending::Elsewhere));
        assert_eq!(evidence(LinkState::Linked, Some(r"C:\Repo\.claude\worktrees\kaava-s03-2"), wt), Evidence::Pending(IsolatePending::Elsewhere), "a sibling with the same start");
        assert_eq!(evidence(LinkState::Linked, None, wt), Evidence::Pending(IsolatePending::Starting));
        assert_eq!(evidence(LinkState::Pending, Some(r"C:\Repo\.claude\worktrees\kaava-s03"), wt), Evidence::Pending(IsolatePending::Starting));
        assert_eq!(evidence(LinkState::NotLinked, None, wt), Evidence::Pending(IsolatePending::NotLinked));
    }

    /// X7's "0 mutating git": this module runs no process and writes no file.
    #[test]
    fn isolate_runs_no_process_and_writes_nothing() {
        let src = include_str!("isolate.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        for bad in ["Command::new", "std::process", "git::output", "git::read", "fs::write", "File::create", "OpenOptions"] {
            assert!(!code.contains(bad), "isolate.rs uses {bad}");
        }
    }
}
