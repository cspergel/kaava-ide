//! The planning files survey's contract (the controller plan, "Decided 2026-11-27 (the user):
//! planning presets for existing projects"; [`FEATURE_PLAN_SURVEY`]), shared with the frontend
//! (`apps/desktop/src/plan.test.ts`) through `fixtures/plan_survey_msgs.json`: each entry parses to
//! exactly the value here, and that value serializes to exactly the entry. In a file of its own, so
//! the other fixture files' counts stay as they are.
use kaava_ipc::{ClientMsg, FEATURE_PLAN_SURVEY, ServerMsg, SurveyFile};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/plan_survey_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn file(path: &str, bytes: u64) -> SurveyFile {
    SurveyFile { path: path.into(), bytes, section: None }
}

fn client(name: &str) -> ClientMsg {
    match name {
        "plan_survey" => ClientMsg::PlanSurvey { path: r"C:\Work\App".into() },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "plan_survey" => ServerMsg::PlanSurvey {
            path: r"C:\Work\App".into(),
            existing: true,
            history: true,
            files: vec![
                file("ROADMAP.md", 2048),
                file("TODO.md", 310),
                file("docs/plans/2026-11-20-offline.md", 18_000),
                file("CHANGELOG.md", 92_000),
                SurveyFile { section: Some("Roadmap".into()), ..file("README.md", 5100) },
            ],
            more: 3,
            kaava_plans: true,
            skills: vec!["to-tickets".into(), "tdd".into()],
        },
        "plan_survey_new" => ServerMsg::PlanSurvey { path: r"C:\Work\New".into(), existing: false, history: false, files: vec![], more: 0, kaava_plans: false, skills: vec![] },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_survey_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_PLAN_SURVEY, "plan_survey");
    for (name, j) in entries("client") {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in entries("server") {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// A survey without a folder, or with a size that is no size, is refused, never guessed.
#[test]
fn a_bad_survey_message_is_refused() {
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "plan_survey"})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "plan_survey", "path": "C:\\a", "existing": true, "history": false, "files": [{"path": "TODO.md", "bytes": -1}]})).is_err());
    assert!(serde_json::from_value::<ServerMsg>(json!({"type": "plan_survey", "path": "C:\\a", "history": false, "files": []})).is_err(), "existing is never assumed");
}
