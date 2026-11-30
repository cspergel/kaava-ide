//! `session/update` notifications into Kaava's [`AcpEvent`]s (the ACP plan, §2.2 and X3), and the
//! neutral facts the radar takes from them (edit calls' files).
//!
//! - message chunks (`agent_message_chunk`, `user_message_chunk`, `agent_thought_chunk`): their text
//!   blocks (another block is named, never fetched: "[image]");
//! - `tool_call` and `tool_call_update`: merged by `toolCallId`, sent whole each time ([`AcpTool`]):
//!   kind, title, status, the command (`rawInput`), the paths (`locations` and diffs, absolute, as
//!   written: a relative one is made absolute against the session's folder), the diffs, the output;
//! - `plan`, `current_mode_update`, `usage_update`;
//! - the other v1 variants Kaava reads nothing of yet (commands, config options, session info) are
//!   known and skipped; anything else is unknown, counted and ignored (AA12). Nothing here fails.

use std::collections::HashMap;

use kaava_ipc::acp::{AcpCost, AcpDiff, AcpEvent, AcpPlanEntry, AcpRole, AcpTool, AcpToolKind, AcpToolStatus};
use serde_json::Value;

/// The most of one text Kaava keeps (a message chunk, an output, a raw input), in bytes.
pub const TEXT_CAP: usize = 1 << 20;
/// The most of a tool's output or raw input kept, in bytes.
pub const TOOL_TEXT_CAP: usize = 64 * 1024;
/// The most paths or diffs one tool keeps.
const MAX_PATHS: usize = 256;
/// The most tool calls a session keeps merged (the oldest go first).
const MAX_TOOLS: usize = 4096;

/// What one update was.
#[derive(Debug, PartialEq)]
pub enum Update {
    Events(Vec<AcpEvent>),
    /// A v1 variant Kaava shows nothing of yet.
    Skipped,
    /// A variant (or a shape) this build doesn't know.
    Unknown,
}

/// A session's tool calls as merged so far, and its folder.
pub struct Tools {
    map: HashMap<String, AcpTool>,
    order: std::collections::VecDeque<String>,
    cwd: String,
}

impl Tools {
    pub fn new(cwd: &str) -> Self {
        Self { map: HashMap::new(), order: std::collections::VecDeque::new(), cwd: cwd.to_owned() }
    }

    /// Tool call `v` (a `tool_call`, a `tool_call_update`, or a permission request's `toolCall`)
    /// merged into what is known of it: the whole call now. `None`: no `toolCallId`.
    pub fn merge(&mut self, v: &Value) -> Option<AcpTool> {
        let id = v.get("toolCallId")?.as_str()?.to_owned();
        let mut t = self.map.get(&id).cloned().unwrap_or_else(|| AcpTool { tool_call_id: id.clone(), kind: None, title: None, status: None, command: None, raw_input: None, paths: vec![], outside: false, diffs: vec![], output: None });
        if let Some(k) = v.get("kind").and_then(|k| serde_json::from_value::<AcpToolKind>(k.clone()).ok()) {
            t.kind = Some(k);
        }
        if let Some(s) = v.get("title").and_then(Value::as_str) {
            t.title = Some(cap(s, TOOL_TEXT_CAP));
        }
        if let Some(s) = v.get("status").and_then(|k| serde_json::from_value::<AcpToolStatus>(k.clone()).ok()) {
            t.status = Some(s);
        }
        if let Some(raw) = v.get("rawInput").filter(|r| !r.is_null()) {
            t.command = command_of(raw);
            t.raw_input = Some(cap(&raw.to_string(), TOOL_TEXT_CAP));
        }
        if let Some(locs) = v.get("locations").and_then(Value::as_array) {
            for l in locs {
                if let Some(p) = l.get("path").and_then(Value::as_str) {
                    self.add_path(&mut t, p);
                }
            }
        }
        if let Some(content) = v.get("content").and_then(Value::as_array) {
            let mut out = String::new();
            for c in content {
                match c.get("type").and_then(Value::as_str) {
                    Some("diff") => {
                        let Some(path) = c.get("path").and_then(Value::as_str) else { continue };
                        let path = self.absolute(path);
                        self.add_path(&mut t, &path);
                        if t.diffs.len() < MAX_PATHS {
                            t.diffs.push(AcpDiff { path, old_text: c.get("oldText").and_then(Value::as_str).map(|s| cap(s, TOOL_TEXT_CAP)), new_text: c.get("newText").and_then(Value::as_str).map(|s| cap(s, TOOL_TEXT_CAP)).unwrap_or_default() });
                        }
                    }
                    Some("content") => {
                        if let Some(text) = block_text(c.get("content").unwrap_or(&Value::Null)) {
                            if !out.is_empty() {
                                out.push('\n');
                            }
                            out.push_str(&text);
                        }
                    }
                    _ => {}
                }
            }
            if !out.is_empty() {
                t.output = Some(cap(&out, TOOL_TEXT_CAP));
            }
        }
        let fold = super::fold(&self.cwd);
        t.outside = t.paths.iter().any(|p| {
            let f = super::fold(p);
            !(f == fold || f.starts_with(&format!("{fold}\\")))
        });
        if !self.map.contains_key(&id) {
            self.order.push_back(id.clone());
            if self.order.len() > MAX_TOOLS
                && let Some(old) = self.order.pop_front()
            {
                self.map.remove(&old);
            }
        }
        self.map.insert(id, t.clone());
        Some(t)
    }

    /// A path as the protocol must give it (absolute); one that isn't is made so against the
    /// session's folder, never shortened or made relative.
    fn absolute(&self, p: &str) -> String {
        if kaava_ipc::shell::is_absolute(p) {
            p.to_owned()
        } else {
            format!("{}\\{}", self.cwd.trim_end_matches(['\\', '/']), p.trim_start_matches(['\\', '/']))
        }
    }

    fn add_path(&self, t: &mut AcpTool, p: &str) {
        let p = self.absolute(p);
        if t.paths.len() < MAX_PATHS && !t.paths.contains(&p) {
            t.paths.push(p);
        }
    }
}

/// A raw input's command, in full: `command` as a string, or an argument list joined by spaces.
fn command_of(raw: &Value) -> Option<String> {
    let c = match raw {
        Value::String(s) => return Some(cap(s, TOOL_TEXT_CAP)),
        Value::Object(o) => o.get("command").or_else(|| o.get("cmd"))?,
        _ => return None,
    };
    match c {
        Value::String(s) => Some(cap(s, TOOL_TEXT_CAP)),
        Value::Array(a) => Some(cap(&a.iter().map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned)).collect::<Vec<_>>().join(" "), TOOL_TEXT_CAP)),
        _ => None,
    }
}

/// A content block's text: a text block's own; another kind named ("[image]"), its data never kept.
fn block_text(b: &Value) -> Option<String> {
    match b.get("type").and_then(Value::as_str)? {
        "text" => b.get("text").and_then(Value::as_str).map(|s| cap(s, TEXT_CAP)),
        "resource_link" => Some(format!("[link: {}]", cap(b.get("uri").and_then(Value::as_str).unwrap_or(""), 2048))),
        other => Some(format!("[{}]", cap(other, 32))),
    }
}

/// `s`, at most `max` bytes (cut on a character boundary).
pub fn cap(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// One `session/update`'s params into events (see the module docs).
pub fn update(params: &Value, tools: &mut Tools) -> Update {
    let Some(u) = params.get("update") else { return Update::Unknown };
    let Some(kind) = u.get("sessionUpdate").and_then(Value::as_str) else { return Update::Unknown };
    let ev = match kind {
        "agent_message_chunk" | "user_message_chunk" | "agent_thought_chunk" => {
            let role = match kind {
                "agent_message_chunk" => AcpRole::Agent,
                "user_message_chunk" => AcpRole::User,
                _ => AcpRole::Thought,
            };
            let Some(text) = block_text(u.get("content").unwrap_or(&Value::Null)) else { return Update::Unknown };
            AcpEvent::Message { role, message_id: u.get("messageId").and_then(Value::as_str).map(str::to_owned), text }
        }
        "tool_call" | "tool_call_update" => match tools.merge(u) {
            Some(tool) => AcpEvent::Tool { tool },
            None => return Update::Unknown,
        },
        "plan" => {
            let Some(entries) = u.get("entries").and_then(Value::as_array) else { return Update::Unknown };
            AcpEvent::Plan {
                entries: entries
                    .iter()
                    .take(256)
                    .filter_map(|e| {
                        Some(AcpPlanEntry { content: cap(e.get("content")?.as_str()?, 4096), priority: e.get("priority").and_then(Value::as_str).map(str::to_owned), status: e.get("status").and_then(Value::as_str).map(str::to_owned) })
                    })
                    .collect(),
            }
        }
        "current_mode_update" => match u.get("currentModeId").and_then(Value::as_str) {
            Some(m) => AcpEvent::Mode { current: m.to_owned() },
            None => return Update::Unknown,
        },
        "usage_update" => {
            let (Some(used), Some(size)) = (u.get("used").and_then(Value::as_u64), u.get("size").and_then(Value::as_u64)) else { return Update::Unknown };
            let cost = u.get("cost").and_then(|c| Some(AcpCost { amount: c.get("amount")?.as_number()?.clone(), currency: c.get("currency").and_then(Value::as_str).unwrap_or("").to_owned() }));
            AcpEvent::Usage { used, size, cost }
        }
        "available_commands_update" | "config_option_update" | "session_info_update" => return Update::Skipped,
        _ => return Update::Unknown,
    };
    Update::Events(vec![ev])
}

/// The files an edit call writes (the collision radar's), for a tool of kind edit, delete or move.
pub fn edited(t: &AcpTool) -> &[String] {
    match t.kind {
        Some(AcpToolKind::Edit | AcpToolKind::Delete | AcpToolKind::Move) => &t.paths,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn up(tools: &mut Tools, u: Value) -> Update {
        update(&json!({"sessionId": "s", "update": u}), tools)
    }

    #[test]
    fn tool_calls_merge_and_paths_stay_absolute_as_written() {
        let mut t = Tools::new(r"C:\Work\Shop");
        let Update::Events(e) = up(&mut t, json!({"sessionUpdate": "tool_call", "toolCallId": "c1", "title": "Edit", "kind": "edit", "status": "pending", "locations": [{"path": "C:\\Work\\Shop\\Api\\User.ts", "line": 3}]})) else { panic!() };
        let AcpEvent::Tool { tool } = &e[0] else { panic!() };
        assert_eq!(tool.paths, [r"C:\Work\Shop\Api\User.ts"], "Windows case kept");
        assert!(!tool.outside);
        let Update::Events(e) = up(&mut t, json!({"sessionUpdate": "tool_call_update", "toolCallId": "c1", "status": "completed", "content": [{"type": "diff", "path": "C:\\Work\\Shop\\Api\\Other.ts", "oldText": "a", "newText": "b"}, {"type": "diff", "path": "rel\\x.ts", "newText": "n"}]})) else { panic!() };
        let AcpEvent::Tool { tool } = &e[0] else { panic!() };
        assert_eq!((tool.title.as_deref(), tool.status), (Some("Edit"), Some(AcpToolStatus::Completed)), "merged");
        assert_eq!(tool.paths, [r"C:\Work\Shop\Api\User.ts", r"C:\Work\Shop\Api\Other.ts", r"C:\Work\Shop\rel\x.ts"]);
        assert_eq!(edited(tool), tool.paths.as_slice());
        let Update::Events(e) = up(&mut t, json!({"sessionUpdate": "tool_call", "toolCallId": "c2", "kind": "execute", "rawInput": {"command": ["pnpm", "test"]}, "locations": [{"path": "D:\\Elsewhere\\x"}]})) else { panic!() };
        let AcpEvent::Tool { tool } = &e[0] else { panic!() };
        assert_eq!(tool.command.as_deref(), Some("pnpm test"));
        assert!(tool.outside, "outside this project");
        assert!(edited(tool).is_empty(), "an execute call edits nothing the radar names");
    }

    #[test]
    fn messages_plans_usage_and_modes_and_unknown_variants() {
        let mut t = Tools::new(r"C:\x");
        assert_eq!(up(&mut t, json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "hi"}})), Update::Events(vec![AcpEvent::Message { role: AcpRole::Agent, message_id: None, text: "hi".into() }]));
        assert_eq!(up(&mut t, json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "image", "data": "AAAA", "mimeType": "image/png"}})), Update::Events(vec![AcpEvent::Message { role: AcpRole::Agent, message_id: None, text: "[image]".into() }]));
        assert!(matches!(up(&mut t, json!({"sessionUpdate": "usage_update", "used": 5, "size": 10, "cost": {"amount": 0.5, "currency": "USD"}})), Update::Events(ref e) if matches!(&e[0], AcpEvent::Usage { used: 5, size: 10, cost: Some(_) })));
        assert_eq!(up(&mut t, json!({"sessionUpdate": "current_mode_update", "currentModeId": "plan"})), Update::Events(vec![AcpEvent::Mode { current: "plan".into() }]));
        assert_eq!(up(&mut t, json!({"sessionUpdate": "available_commands_update", "availableCommands": []})), Update::Skipped);
        assert_eq!(up(&mut t, json!({"sessionUpdate": "subagent_update"})), Update::Unknown);
        assert_eq!(up(&mut t, json!({"sessionUpdate": "tool_call"})), Update::Unknown, "no id");
        assert_eq!(update(&json!({"x": 1}), &mut t), Update::Unknown);
    }

    #[test]
    fn caps_cut_on_a_character_boundary() {
        assert_eq!(cap("aé", 2), "a");
        assert_eq!(cap("abc", 5), "abc");
    }
}
