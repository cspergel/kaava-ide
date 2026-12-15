//! A mission's title from a cheap model call (kaava-native `docs/PLAN-next-stretch.md`, Step 2;
//! the user's decision, 2026-12-15): what is asked, and how the answer is read.
//!
//! The call itself is Claude Code in print mode under the user's own login (see [`args`]); this
//! module only builds its instruction and reads its output, so both are tested without a model.
use crate::missions::Verdict;

/// The model Claude Code is asked for (its alias for the current Haiku).
pub const MODEL: &str = "haiku";
/// The prompt's characters shown to the model at most.
const PROMPT_CHARS: usize = 1200;

/// The instruction for one mission: the user's prompt, and the previous mission's title if the
/// tab had one.
pub fn instruction(prompt: &str, before: Option<&str>) -> String {
    let prompt: String = prompt.chars().take(PROMPT_CHARS).collect();
    let mut s = String::from(
        "You name work sessions in a terminal app. Read the developer's request below and reply with \
         JSON only, no other text: {\"title\": \"<3 to 7 words, plain, no quotes, no trailing period>\"",
    );
    match before {
        Some(b) => {
            s.push_str(", \"same\": <true if the request continues the previous goal, else false>}.\n");
            s.push_str("Previous goal: ");
            s.push_str(&b.replace(['\r', '\n'], " "));
            s.push('\n');
        }
        None => s.push_str("}.\n"),
    }
    s.push_str("Request:\n<<<\n");
    s.push_str(&prompt);
    s.push_str("\n>>>\n");
    s
}

/// The JSON schema the answer must match (`--json-schema`).
pub fn schema(with_same: bool) -> String {
    if with_same {
        r#"{"type":"object","properties":{"title":{"type":"string"},"same":{"type":"boolean"}},"required":["title","same"]}"#.into()
    } else {
        r#"{"type":"object","properties":{"title":{"type":"string"}},"required":["title"]}"#.into()
    }
}

/// The plugin Kaava ships (its hooks must not run in the title call).
pub const PLUGIN: &str = "kaava-events";

/// Claude Code's arguments for one title call: print mode, the cheap model, no tools, no MCP
/// servers, no hooks (Kaava's plugin off as well), not saved to disk, the answer as JSON.
/// The instruction goes on stdin. `plugin_key` is Kaava's plugin as `enabledPlugins` names it
/// (`kaava-events@<marketplace>`), when known.
pub fn args(with_same: bool, plugin_key: Option<&str>) -> Vec<String> {
    let mut settings = serde_json::json!({ "disableAllHooks": true });
    if let Some(k) = plugin_key {
        settings["enabledPlugins"] = serde_json::json!({ k: false });
    }
    [
        "-p", "--model", MODEL, "--output-format", "json", "--json-schema", &schema(with_same), "--settings", &settings.to_string(),
        "--tools", "", "--strict-mcp-config", "--no-session-persistence", "--max-turns", "3",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The child's environment additions: no CLAUDE.md, no auto memory, and none of a tab's hook
/// variables (the supervisor's own environment has none; removed again to be sure).
pub const ENV_SET: [(&str, &str); 2] = [("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"), ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")];
pub const ENV_REMOVE: [&str; 3] = ["KAAVA_SESSION_ID", "KAAVA_HOOK_PORT", "KAAVA_HOOK_TOKEN"];

/// Reads Claude Code's `--output-format json` output: `structured_output` when the schema was
/// met, else its `result` text, which should hold the JSON asked for (alone, or inside a code
/// fence or other text). `None` when nothing usable came.
pub fn read(stdout: &str) -> Option<Verdict> {
    let outer: serde_json::Value = serde_json::from_str(stdout.trim()).ok()?;
    if outer.get("is_error").and_then(|v| v.as_bool()) == Some(true) {
        return None;
    }
    let inner: serde_json::Value = match outer.get("structured_output").filter(|v| v.is_object()) {
        Some(v) => v.clone(),
        None => {
            let text = outer.get("result")?.as_str()?;
            let (start, end) = (text.find('{')?, text.rfind('}')?);
            if end < start {
                return None;
            }
            serde_json::from_str(&text[start..=end]).ok()?
        }
    };
    let title = inner.get("title").and_then(|t| t.as_str()).map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
    let same = inner.get("same").and_then(|v| v.as_bool()).unwrap_or(false);
    (title.is_some() || same).then_some(Verdict { title, same })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(result: &str) -> String {
        serde_json::json!({ "type": "result", "is_error": false, "result": result }).to_string()
    }

    #[test]
    fn it_reads_the_title_and_same_alone_fenced_or_inside_text() {
        assert_eq!(read(&out(r#"{"title": "Resume after restart", "same": false}"#)), Some(Verdict { title: Some("Resume after restart".into()), same: false }));
        assert_eq!(read(&out("```json\n{\"title\":\"Shrink the installer\",\"same\":true}\n```")), Some(Verdict { title: Some("Shrink the installer".into()), same: true }));
        assert_eq!(read(&out("Here: {\"title\": \"X\"} done")), Some(Verdict { title: Some("X".into()), same: false }));
    }

    #[test]
    fn structured_output_wins_over_the_text() {
        let o = serde_json::json!({ "is_error": false, "result": "{\"title\":\"From text\"}", "structured_output": { "title": "From schema", "same": true } });
        assert_eq!(read(&o.to_string()), Some(Verdict { title: Some("From schema".into()), same: true }));
    }

    #[test]
    fn the_call_runs_no_tools_no_hooks_no_mcp_and_is_not_saved() {
        let a = args(true, Some("kaava-events@kaava"));
        let at = |f: &str| a.iter().position(|x| x == f).map(|i| a[i + 1].as_str());
        assert_eq!(at("--model"), Some("haiku"));
        assert_eq!(at("--tools"), Some(""));
        let settings: serde_json::Value = serde_json::from_str(at("--settings").unwrap()).unwrap();
        assert_eq!(settings["disableAllHooks"], true);
        assert_eq!(settings["enabledPlugins"]["kaava-events@kaava"], false);
        assert!(a.contains(&"--strict-mcp-config".to_string()) && a.contains(&"--no-session-persistence".to_string()) && a[0] == "-p");
        assert!(at("--json-schema").unwrap().contains("\"same\""));
        assert!(!args(false, None)[..].iter().any(|x| x.contains("same") || x.contains("enabledPlugins")));
    }

    #[test]
    fn nothing_usable_is_none() {
        assert_eq!(read(""), None);
        assert_eq!(read("not json"), None);
        assert_eq!(read(&out("no braces here")), None);
        assert_eq!(read(&out(r#"{"title": "  "}"#)), None);
        assert_eq!(read(&serde_json::json!({ "is_error": true, "result": "{\"title\":\"X\"}" }).to_string()), None);
        assert_eq!(read(&out("} {")), None);
    }

    #[test]
    fn the_instruction_holds_the_prompt_cut_and_the_previous_goal_on_one_line() {
        let s = instruction(&"a".repeat(5000), Some("Build\nmissions"));
        assert!(s.contains("Previous goal: Build missions\n"));
        assert!(s.contains("\"same\""));
        assert_eq!(s.matches('a').count() - instruction("", Some("Build\nmissions")).matches('a').count(), PROMPT_CHARS);
        let t = instruction("fix it", None);
        assert!(!t.contains("same") && t.contains("fix it"));
    }
}
