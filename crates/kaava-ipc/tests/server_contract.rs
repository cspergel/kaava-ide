//! Server → client contract, shared with the frontend (`apps/desktop/src/protocol.test.ts`): the
//! frontend parses exactly these messages and decodes exactly these output frames.
use kaava_ipc::{Program, ServerMsg, SessionInfo, decode_output, encode_output};
use serde_json::Value;

fn entries(raw: &str) -> Vec<Value> {
    serde_json::from_str::<Value>(raw).unwrap().as_array().unwrap().clone()
}

fn info(session_id: u32, title: &str, program: Program, alive: bool, exit_code: Option<u32>) -> SessionInfo {
    SessionInfo { session_id, title: title.into(), program, alive, exit_code }
}

fn expected(name: &str) -> ServerMsg {
    let claude = || info(1, "S01 · Claude Code", Program::Claude, true, None);
    match name {
        "welcome" => ServerMsg::Welcome { supervisor_version: "0.0.1".into() },
        "spawned" => ServerMsg::Spawned { session: claude() },
        "sessions_empty" => ServerMsg::Sessions { sessions: vec![] },
        "sessions" => ServerMsg::Sessions {
            sessions: vec![claude(), info(u32::MAX, "S02 · Shell", Program::Shell, false, Some(0xC000_013A))],
        },
        "attached" => ServerMsg::Attached { session: info(2, "S02 · Shell", Program::Shell, false, Some(0)) },
        "exited" => ServerMsg::Exited { session_id: 2, exit_code: Some(0) },
        "exited_no_code" => ServerMsg::Exited { session_id: 3, exit_code: None },
        "error_unauthorized" => ServerMsg::Error { message: "unauthorized".into() },
        "error" => ServerMsg::Error { message: "already attached to session 3".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

/// Exhaustive on purpose: a new `ServerMsg` variant fails to compile here until it has a fixture.
fn tag(msg: &ServerMsg) -> &'static str {
    match msg {
        ServerMsg::Welcome { .. } => "welcome",
        ServerMsg::Spawned { .. } => "spawned",
        ServerMsg::Sessions { .. } => "sessions",
        ServerMsg::Attached { .. } => "attached",
        ServerMsg::Exited { .. } => "exited",
        ServerMsg::Error { .. } => "error",
    }
}

#[test]
fn server_messages_match_shared_fixture_in_both_directions() {
    let mut tags = std::collections::BTreeSet::new();
    for e in entries(include_str!("../fixtures/server_msgs.json")) {
        let name = e["name"].as_str().unwrap();
        let want = expected(name);
        assert_eq!(serde_json::to_value(&want).unwrap(), e["json"], "{name}: serialize");
        assert_eq!(serde_json::from_value::<ServerMsg>(e["json"].clone()).unwrap(), want, "{name}: deserialize");
        tags.insert(tag(&want));
    }
    assert_eq!(tags.len(), 6, "every ServerMsg variant needs a fixture entry: {tags:?}");
}

#[test]
fn output_frames_match_shared_fixture() {
    let fx = entries(include_str!("../fixtures/output_frames.json"));
    assert_eq!(fx.len(), 3);
    for e in fx {
        let name = e["name"].as_str().unwrap();
        let bytes = |k: &str| -> Vec<u8> { e[k].as_array().unwrap().iter().map(|b| b.as_u64().unwrap() as u8).collect() };
        let id = u32::try_from(e["session_id"].as_u64().unwrap()).unwrap();
        let (payload, frame) = (bytes("payload"), bytes("frame"));
        assert_eq!(encode_output(id, &payload), frame, "{name}: encode");
        assert_eq!(decode_output(&frame), Some((id, &payload[..])), "{name}: decode");
    }
}
