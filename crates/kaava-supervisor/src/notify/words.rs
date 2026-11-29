//! The words of a push (the phone companion plan, §2.8): one function, ported from the desktop's
//! `osNotify.ts` (`minimal`), so a phone says what the Windows notification says: "App · S02 Done",
//! "App · S03 needs you". The project's name is its folder's last segment (`state/projects.ts`
//! `folderName`); the tab's chip is the desktop's own number for it, read from its saved layout
//! (`chips`, by the session's key). Never a title, a prompt, a path or screen text.
//!
//! `fixtures/push_words.json` holds the cases both sides read (`ui/Push.test.tsx` too), so the
//! two can't drift apart.

use kaava_ipc::{PushWait, TriggerKind, push_tool_ok};

/// What a tab's words say: the project's name, its chip (if the desktop has one), its state.
pub fn minimal(project: &str, chip: Option<u32>, kind: TriggerKind) -> String {
    let tab = match chip {
        Some(n) => format!("S{n:02}"),
        None => "a tab".to_owned(),
    };
    let state = match kind {
        TriggerKind::Done => "Done",
        TriggerKind::NeedsYou => "needs you",
        TriggerKind::Failed => "failed",
        // Never raised here (only a newer supervisor's word reads as it).
        TriggerKind::Unknown => "changed",
    };
    format!("{project} · {tab} {state}")
}

/// A Needs you's words (the ACP plan's §2.7, phone approvals), from what the Spy knows: Claude's
/// `waitingFor` and the lead's tool now. A permission prompt names the tool ("App · S03 needs you ·
/// Bash"), a question says so ("App · S04 has a question"), any other wait is "needs you". A tool
/// name not of [`push_tool_ok`]'s shape is left out. Never the command, a path or a title. The same
/// rule as `osNotify.ts`'s `needsYou` (`fixtures/push_words.json`'s `needs`).
///
/// Returns the words, the waiting kind, and the tool the words name.
pub fn needs_you(project: &str, chip: Option<u32>, waiting: Option<&str>, tool: Option<&str>) -> (String, Option<PushWait>, Option<String>) {
    let base = minimal(project, chip, TriggerKind::NeedsYou);
    let kind = PushWait::of(waiting);
    match kind {
        Some(PushWait::Permission) => match tool.filter(|t| push_tool_ok(t)) {
            Some(t) => (format!("{base} · {t}"), kind, Some(t.to_owned())),
            None => (base, kind, None),
        },
        Some(PushWait::Question) => (format!("{} has a question", base.strip_suffix(" needs you").unwrap_or(&base)), kind, None),
        _ => (base, kind, None),
    }
}

/// `C:\Work\App\` tidied as `state/projects.ts` does: `\` separators, no doubled or trailing one
/// (a drive root keeps its `\`; a UNC path its leading `\\`).
fn tidy(folder: &str) -> String {
    let f = folder.trim().replace('/', "\\");
    let unc = f.starts_with("\\\\");
    let rest = if unc { &f[2..] } else { &f[..] };
    let mut out = String::with_capacity(f.len());
    if unc {
        out.push_str("\\\\");
    }
    let mut prev = false;
    for c in rest.chars() {
        let sep = c == '\\';
        if !(sep && prev) {
            out.push(c);
        }
        prev = sep;
    }
    while out.ends_with('\\') && !(unc && out.len() <= 2) {
        out.pop();
    }
    if out.len() == 2 && out.as_bytes()[1] == b':' && out.as_bytes()[0].is_ascii_alphabetic() {
        out.push('\\');
    }
    out
}

/// A project's name from its folder: the last segment (`C:\Work\DippMe` → `DippMe`); a drive
/// root is itself; no folder is "Sessions" (`projects.ts`'s `NO_FOLDER_NAME`).
pub fn folder_name(folder: Option<&str>) -> String {
    let Some(folder) = folder.filter(|f| !f.trim().is_empty()) else { return "Sessions".to_owned() };
    let f = tidy(folder);
    if f.len() == 3 && f.ends_with(":\\") {
        return f;
    }
    match f.rfind('\\') {
        Some(i) if i + 1 < f.len() => f[i + 1..].to_owned(),
        _ => f,
    }
}

/// A file's name without its folders (Detailed's file names): control characters dropped, at most
/// 64 characters.
pub fn file_name(path: &str) -> String {
    let tail = path.rsplit(['\\', '/']).next().unwrap_or(path);
    tail.chars().filter(|c| !c.is_control()).take(64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases `ui/Push.test.tsx` reads too: the same words on both sides. (Since 2026-11-28 the
    /// Windows notification itself is shown with these, by `toast.rs`.)
    #[test]
    fn the_words_are_the_desktop_notifications_words() {
        let raw: serde_json::Value = serde_json::from_str(include_str!("../../../kaava-ipc/fixtures/push_words.json")).unwrap();
        let cases = raw["words"].as_array().unwrap();
        assert!(cases.len() >= 4);
        for c in cases {
            let kind = match c["kind"].as_str().unwrap() {
                "done" => TriggerKind::Done,
                "needsYou" => TriggerKind::NeedsYou,
                "failed" => TriggerKind::Failed,
                k => panic!("{k}"),
            };
            let chip = c["chip"].as_u64().map(|n| n as u32);
            assert_eq!(minimal(c["project"].as_str().unwrap(), chip, kind), c["body"].as_str().unwrap(), "{c}");
        }
        let needs = raw["needs"].as_array().unwrap();
        assert!(needs.len() >= 8);
        for c in needs {
            let chip = c["chip"].as_u64().map(|n| n as u32);
            let (body, kind, tool) = needs_you(c["project"].as_str().unwrap(), chip, c["waiting"].as_str(), c["tool"].as_str());
            assert_eq!(body, c["body"].as_str().unwrap(), "{c}");
            assert_eq!(kind.map(|k| serde_json::to_value(k).unwrap()), c.get("kind").filter(|k| !k.is_null()).cloned(), "{c}");
            assert_eq!(tool.as_deref(), c["sent_tool"].as_str(), "{c}");
        }
        for c in raw["folders"].as_array().unwrap() {
            assert_eq!(folder_name(c["folder"].as_str()), c["name"].as_str().unwrap(), "{c}");
        }
    }

    #[test]
    fn a_file_name_keeps_no_folder() {
        assert_eq!(file_name(r"C:\Users\someone\secret-plans\src\main.rs"), "main.rs");
        assert_eq!(file_name("a/b/c.ts"), "c.ts");
        assert_eq!(file_name("x\u{1b}[31my.rs"), "x[31my.rs");
        assert_eq!(file_name(&"n".repeat(100)).len(), 64);
    }
}
