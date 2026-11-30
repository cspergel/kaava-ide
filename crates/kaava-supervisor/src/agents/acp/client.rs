//! What Kaava sends an ACP agent, and what it reads of the agent's answers to `initialize` and
//! `session/new` (the ACP plan, §2.5). The params of every method Kaava sends are built here; a
//! permission request's answer is built only in `answer.rs`.
//!
//! - `initialize`: protocol version 1 (AX1), and the client's capabilities as AX3 says: **no file
//!   system, no terminal**, no terminal sign-in, nothing else (an omitted capability is
//!   unsupported). `clientInfo` is Kaava's.
//! - `session/new`, `session/load`, `session/resume`: the folder, and **no MCP servers**; never a
//!   `systemPrompt`, `additionalDirectories` or behaviour `_meta` (Kaava never changes an agent's
//!   config).
//! - `session/prompt`: one text block, the user's text.

use kaava_ipc::acp::{ACP_PROTOCOL_VERSION, AcpAuthMethod, AcpMode, AcpResumeHow, AcpStopReason};
use serde_json::{Value, json};

/// The client's capabilities (AX3): exactly these.
pub fn client_capabilities() -> Value {
    json!({ "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false, "auth": { "terminal": false } })
}

pub fn initialize() -> Value {
    json!({ "protocolVersion": ACP_PROTOCOL_VERSION, "clientCapabilities": client_capabilities(), "clientInfo": { "name": "kaava", "title": "Kaava", "version": env!("CARGO_PKG_VERSION") } })
}

pub fn new_session(cwd: &str) -> Value {
    json!({ "cwd": cwd, "mcpServers": [] })
}

pub fn load_session(conv: &str, cwd: &str) -> Value {
    json!({ "sessionId": conv, "cwd": cwd, "mcpServers": [] })
}

pub fn resume_session(conv: &str, cwd: &str) -> Value {
    json!({ "sessionId": conv, "cwd": cwd, "mcpServers": [] })
}

pub fn list_sessions(cwd: &str) -> Value {
    json!({ "cwd": cwd })
}

pub fn close_session(conv: &str) -> Value {
    json!({ "sessionId": conv })
}

pub fn prompt(conv: &str, text: &str) -> Value {
    json!({ "sessionId": conv, "prompt": [{ "type": "text", "text": text }] })
}

pub fn cancel(conv: &str) -> Value {
    json!({ "sessionId": conv })
}

pub fn set_mode(conv: &str, mode: &str) -> Value {
    json!({ "sessionId": conv, "modeId": mode })
}

pub fn authenticate(method: &str) -> Value {
    json!({ "methodId": method })
}

/// What the agent's `initialize` answer says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AgentCaps {
    pub load: bool,
    pub resume: bool,
    pub list: bool,
    pub close: bool,
    pub auth_methods: Vec<AcpAuthMethod>,
}

impl AgentCaps {
    /// How a conversation is resumed: `session/load` when advertised, else `session/resume`.
    pub fn resume_how(&self) -> Option<AcpResumeHow> {
        if self.load {
            Some(AcpResumeHow::Load)
        } else if self.resume {
            Some(AcpResumeHow::Resume)
        } else {
            None
        }
    }
}

/// Why `initialize`'s answer is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitRefused {
    /// The agent speaks another version (AX1).
    Version(Option<i64>),
}

/// The agent's `initialize` answer: its capabilities, if it speaks v1.
pub fn initialized(result: &Value) -> Result<AgentCaps, InitRefused> {
    let v = result.get("protocolVersion").and_then(Value::as_i64);
    if v != Some(i64::from(ACP_PROTOCOL_VERSION)) {
        return Err(InitRefused::Version(v));
    }
    let caps = result.get("agentCapabilities").cloned().unwrap_or(Value::Null);
    let flag = |v: Option<&Value>| v.is_some_and(|v| v.as_bool() == Some(true) || v.is_object());
    let sc = caps.get("sessionCapabilities");
    let auth_methods = result
        .get("authMethods")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|m| Some(AcpAuthMethod { id: m.get("id")?.as_str()?.to_owned(), name: m.get("name").and_then(Value::as_str).unwrap_or("Sign in").to_owned(), description: m.get("description").and_then(Value::as_str).map(str::to_owned) }))
                .take(16)
                .collect()
        })
        .unwrap_or_default();
    Ok(AgentCaps { load: flag(caps.get("loadSession")), resume: flag(sc.and_then(|s| s.get("resume"))), list: flag(sc.and_then(|s| s.get("list"))), close: flag(sc.and_then(|s| s.get("close"))), auth_methods })
}

/// What a `session/new` (or load, or resume) answer says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewSession {
    pub conv: Option<String>,
    pub modes: Vec<AcpMode>,
    pub current_mode: Option<String>,
}

pub fn session_opened(result: &Value) -> NewSession {
    let modes = result.get("modes");
    NewSession {
        conv: result.get("sessionId").and_then(Value::as_str).map(str::to_owned),
        modes: modes
            .and_then(|m| m.get("availableModes"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        let id = m.get("id")?.as_str()?.to_owned();
                        let name = m.get("name").and_then(Value::as_str).unwrap_or(&id).to_owned();
                        Some(AcpMode { asks_less: kaava_ipc::acp::mode_asks_less(&id, &name), id, name, description: m.get("description").and_then(Value::as_str).map(str::to_owned) })
                    })
                    .take(32)
                    .collect()
            })
            .unwrap_or_default(),
        current_mode: modes.and_then(|m| m.get("currentModeId")).and_then(Value::as_str).map(str::to_owned),
    }
}

/// ACP's `auth_required` error code.
pub const AUTH_REQUIRED: i64 = -32000;

/// Whether an error answer to `session/new` asks the user to sign in.
pub fn auth_required(code: i64, message: &str) -> bool {
    code == AUTH_REQUIRED || message.to_ascii_lowercase().contains("auth")
}

/// A `session/prompt` answer's stop reason.
pub fn stop_reason(result: &Value) -> AcpStopReason {
    match result.get("stopReason").and_then(Value::as_str) {
        Some("end_turn") => AcpStopReason::EndTurn,
        Some("max_tokens") => AcpStopReason::MaxTokens,
        Some("max_turn_requests") => AcpStopReason::MaxTurnRequests,
        Some("refusal") => AcpStopReason::Refusal,
        Some("cancelled") => AcpStopReason::Cancelled,
        _ => AcpStopReason::Unknown,
    }
}

/// `session/list`'s answer: its conversations, those of folder `cwd` only (the agent may list more).
pub fn conversations(result: &Value, cwd: &str) -> Vec<kaava_ipc::acp::AcpConversation> {
    let want = super::fold(cwd);
    result
        .get("sessions")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|s| s.get("cwd").and_then(Value::as_str).is_none_or(|c| super::fold(c) == want))
                .filter_map(|s| {
                    Some(kaava_ipc::acp::AcpConversation {
                        conv_id: s.get("sessionId")?.as_str()?.to_owned(),
                        title: s.get("title").and_then(Value::as_str).map(str::to_owned),
                        updated: s.get("updatedAt").and_then(Value::as_str).map(str::to_owned),
                    })
                })
                .take(200)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AA5 at the source: no file system, no terminal, nothing else advertised; no MCP server, no
    /// system prompt.
    #[test]
    fn kaava_advertises_no_file_system_and_no_terminal_and_sends_no_mcp_server() {
        let init = initialize();
        assert_eq!(init["protocolVersion"], 1);
        assert_eq!(init["clientCapabilities"], json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false, "auth": {"terminal": false}}));
        for p in [new_session(r"C:\x"), load_session("s", r"C:\x"), resume_session("s", r"C:\x")] {
            assert_eq!(p["mcpServers"], json!([]));
            assert!(p.get("systemPrompt").is_none() && p.get("_meta").is_none() && p.get("additionalDirectories").is_none());
        }
        assert_eq!(prompt("s", "hi")["prompt"], json!([{"type": "text", "text": "hi"}]));
    }

    #[test]
    fn only_version_1_is_spoken_and_capabilities_are_read() {
        assert_eq!(initialized(&json!({"protocolVersion": 2})), Err(InitRefused::Version(Some(2))));
        assert_eq!(initialized(&json!({})), Err(InitRefused::Version(None)));
        let c = initialized(&json!({"protocolVersion": 1, "agentCapabilities": {"loadSession": true, "sessionCapabilities": {"list": {}, "close": {}}}, "authMethods": [{"id": "opencode-login", "name": "Log in"}]})).unwrap();
        assert!(c.load && c.list && c.close && !c.resume);
        assert_eq!(c.resume_how(), Some(AcpResumeHow::Load));
        assert_eq!(c.auth_methods[0].id, "opencode-login");
        let r = initialized(&json!({"protocolVersion": 1, "agentCapabilities": {"sessionCapabilities": {"resume": {}}}})).unwrap();
        assert_eq!(r.resume_how(), Some(AcpResumeHow::Resume));
        assert_eq!(initialized(&json!({"protocolVersion": 1})).unwrap().resume_how(), None);
    }

    #[test]
    fn the_list_keeps_the_folders_conversations_only() {
        let r = json!({"sessions": [{"sessionId": "a", "cwd": "C:\\Work\\Shop", "title": "t"}, {"sessionId": "b", "cwd": "c:/work/shop/"}, {"sessionId": "c", "cwd": "C:\\Work\\Other"}]});
        let ids: Vec<_> = conversations(&r, r"C:\Work\Shop").into_iter().map(|c| c.conv_id).collect();
        assert_eq!(ids, ["a", "b"]);
    }
}
