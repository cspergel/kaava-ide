//! Kaava's conversation picker's messages' contract ([`FEATURE_CONVERSATIONS`]; the resume-ux lane),
//! shared with the frontend through `fixtures/conversations_msgs.json`: each entry parses to exactly
//! the value here, and that value serializes to exactly the entry. A `resume_agent` without
//! `conversation` sends the same bytes as before.
use kaava_ipc::{ClientMsg, Conversation, FEATURE_CONVERSATIONS, MAX_CONVERSATIONS, ResumeMode, ResumeRefusal, ServerMsg};
use serde_json::Value;

const A: &str = "475f712f-ca6b-429a-b5e9-acf779222fa9";
const B: &str = "2488c0af-87b6-4c99-9c91-69d76b18fc88";

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/conversations_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "conversations" => ClientMsg::Conversations { cwd: r"C:\Work\Shop".into() },
        "resume_in" => ClientMsg::ResumeIn { cwd: r"C:\Work\Shop".into(), conversation: A.into(), mode: ResumeMode::Resume, cols: 120, rows: 30, agent: None },
        "resume_agent_conversation" => ClientMsg::ResumeAgent { session_id: 4, mode: ResumeMode::Resume, folder: None, profile: None, conversation: Some(A.into()) },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "conversations" => ServerMsg::Conversations {
            cwd: r"C:\Work\Shop".into(),
            conversations: vec![
                Conversation { id: B.into(), prompt: "Plan the release".into(), last_at: 1_764_230_400_000, branch: Some("main".into()), bytes: 18_234 },
                Conversation { id: A.into(), prompt: "Fix the lint errors".into(), last_at: 1_764_144_000_000, branch: None, bytes: 912 },
            ],
        },
        "conversations_none" => ServerMsg::Conversations { cwd: r"D:\Empty".into(), conversations: vec![] },
        "resume_refused_in" => ServerMsg::ResumeRefused { session_id: 0, reason: ResumeRefusal::LiveElsewhere, live_session: None, folder: None },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn every_entry_parses_to_its_value_and_back() {
    for (name, json) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap(), client(&name), "{name}");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), json, "{name}");
    }
    for (name, json) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap(), server(&name), "{name}");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), json, "{name}");
    }
}

#[test]
fn a_resume_agent_without_a_conversation_is_unchanged_and_the_feature_is_named() {
    let m = ClientMsg::ResumeAgent { session_id: 3, mode: ResumeMode::Resume, folder: None, profile: None, conversation: None };
    assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"type":"resume_agent","session_id":3,"mode":"resume"}"#);
    assert_eq!(FEATURE_CONVERSATIONS, "conversations");
    assert_eq!(MAX_CONVERSATIONS, 200);
}
