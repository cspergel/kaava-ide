//! Smart mode's contract (docs/plans/2026-11-28-chief-of-staff-teams.md, Part S;
//! [`FEATURE_SMART`]), shared with the frontend through `fixtures/smart_msgs.json`: each entry
//! parses to exactly the value here and serializes back to exactly the entry. A desktop before Part
//! S reads a `cos` message with `spend` and a ledger offer unchanged (unknown fields ignored, the
//! offer's source `unknown`), and a team without the new fields serializes as before.
use kaava_ipc::{
    ClientMsg, FEATURE_SMART, ServerMsg,
    cos::{LeadModels, LeadSpend, ModelCount, Offer, OfferKind, OfferSource, OfferTrigger, SMART_DEFAULT_MODELS, SMART_MODELS, SMART_TIERS, SpawnFact, model_alias},
    playbooks::{Effort, TeamNode},
};
use serde_json::{Value, json};

fn raw() -> Value {
    serde_json::from_str(include_str!("../fixtures/smart_msgs.json")).unwrap()
}

fn entries(side: &str) -> Vec<(String, Value)> {
    raw()[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn server(name: &str) -> ServerMsg {
    match name {
        "spawn_facts" => ServerMsg::SpawnFacts {
            session_id: 3,
            found: true,
            more: 2,
            spawns: vec![
                SpawnFact { id: "toolu_1".into(), agent_type: Some("kaava-supervisor-impl-1".into()), description: Some("T02 cache schema".into()), model: Some("haiku".into()), effort: Some("low".into()), resolved: Some("claude-haiku-4-5".into()), tokens: Some(4200), status: Some("completed".into()), depth: 2, at: Some(1_795_700_000_000) },
                SpawnFact { id: "toolu_2".into(), depth: 1, ..SpawnFact::default() },
            ],
        },
        "spawn_facts_none" => ServerMsg::SpawnFacts { session_id: 4, spawns: vec![], more: 0, found: false },
        other => panic!("no expected value for {other}"),
    }
}

#[test]
fn the_smart_messages_match_the_shared_fixture_both_ways() {
    for (name, json) in entries("client") {
        let want = match name.as_str() {
            "spawn_facts" => ClientMsg::SpawnFacts { session_id: 3 },
            other => panic!("no expected value for {other}"),
        };
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap(), want, "{name}");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}");
    }
    for (name, json) in entries("server") {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap(), want, "{name}");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}");
    }
    let r = raw();
    let spend = LeadSpend { agents: 9, models: vec![ModelCount { model: "haiku".into(), n: 3 }, ModelCount { model: "sonnet".into(), n: 4 }, ModelCount { model: "opus".into(), n: 2 }], tokens: Some(410_000), est: true, passed: 7, failed: 1, retried: 2 };
    assert_eq!(serde_json::from_value::<LeadSpend>(r["lead_spend"].clone()).unwrap(), spend);
    assert_eq!(serde_json::to_value(&spend).unwrap(), r["lead_spend"]);
    let offer: Offer = serde_json::from_value(r["ledger_offer"].clone()).unwrap();
    assert_eq!((offer.kind, offer.source, offer.trigger, offer.lead.as_deref()), (OfferKind::BriefTweak, OfferSource::Ledger, Some(OfferTrigger::Routing), Some("kaava-supervisor-lead")));
    assert_eq!(serde_json::to_value(&offer).unwrap(), r["ledger_offer"]);
    let lead: TeamNode = serde_json::from_value(r["smart_lead"].clone()).unwrap();
    assert_eq!((lead.models, lead.budget, lead.allowed.as_slice()), (Some(LeadModels::Smart), Some(600_000), ["haiku".to_owned(), "sonnet".to_owned()].as_slice()));
    assert_eq!(serde_json::to_value(&lead).unwrap(), r["smart_lead"]);
}

/// An older client: the new `source` and `trigger` are `unknown` to it; a node without the new
/// fields serializes as before (no `models`, `budget` or `allowed` key); the mode is strict.
#[test]
fn an_older_reader_and_an_older_team_are_unchanged() {
    let plain: TeamNode = serde_json::from_value(json!({ "label": "Desktop lead", "subagents": [] })).unwrap();
    assert_eq!(serde_json::to_value(&plain).unwrap(), json!({ "label": "Desktop lead", "subagents": [] }));
    assert!(serde_json::from_value::<TeamNode>(json!({ "label": "x", "subagents": [], "models": "clever" })).is_err(), "an unknown mode is never guessed");
    assert_eq!(serde_json::from_value::<OfferSource>(json!("something_new")).unwrap(), OfferSource::Unknown);
    assert_eq!(FEATURE_SMART, "smart");
}

/// The allowlist's aliases and the tiers (the recording of 2026-11-28: the file's effort applies).
#[test]
fn the_models_and_tiers_are_the_plans() {
    assert_eq!(SMART_MODELS, ["haiku", "sonnet", "opus", "fable"]);
    assert_eq!(SMART_DEFAULT_MODELS, ["haiku", "sonnet", "opus"]);
    assert_eq!(SMART_TIERS[0], ("haiku", Effort::Low));
    assert!(SMART_TIERS.iter().all(|(m, _)| SMART_MODELS.contains(m)));
    assert_eq!((model_alias("claude-opus-5-5"), model_alias("Sonnet"), model_alias("gpt-5")), (Some("opus"), Some("sonnet"), None));
}
