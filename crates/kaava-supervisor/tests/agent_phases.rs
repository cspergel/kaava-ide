//! P7 (the adapters plan, Task A5): one phase rule per adapter. The supervisor's
//! `Adapter::phase` gives every case of the adapter's shared fixture
//! (`tests/fixtures/agent-phases/<id>.json`) its phase; the desktop's `classify` is held to the same
//! file (`apps/desktop/src/state/agents.test.ts`), so the two can't drift unseen. The fixture's
//! `known_drift` cases are where they differ today: each side is held to its own answer there.
use std::path::PathBuf;

use kaava_supervisor::{
    agents::{ADAPTERS, Phase},
    signals::Facts,
};
use serde_json::Value;

fn fixture(id: &str) -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/agent-phases").join(format!("{id}.json"));
    serde_json::from_slice(&std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

fn word(p: Option<Phase>) -> &'static str {
    match p {
        Some(Phase::Working) => "working",
        Some(Phase::NeedsYou) => "waiting",
        Some(Phase::Idle) => "idle",
        None => "unknown",
    }
}

/// The supervisor's facts for a case: a title or none; the cursor as given (the supervisor always
/// knows it: `null` is its start, shown).
fn facts(case: &Value) -> Facts {
    Facts { title: case["title"].as_str().map(str::to_owned), cursor_hidden: case["cursor_hidden"].as_bool().unwrap_or(false), progress: None, agent: None }
}

#[test]
fn every_adapter_has_its_fixture_and_its_phase_rule_gives_every_case() {
    for a in ADAPTERS {
        let f = fixture(a.id());
        assert_eq!(f["agent"], a.id());
        let cases = f["cases"].as_array().unwrap();
        assert!(cases.len() >= 10, "{}: {} cases", a.id(), cases.len());
        for c in cases {
            assert_eq!(word(a.phase(&facts(c))), c["phase"].as_str().unwrap(), "{}: {}", a.id(), c["name"]);
        }
        for d in f["known_drift"].as_array().into_iter().flatten() {
            for c in d["cases"].as_array().unwrap() {
                assert_eq!(word(a.phase(&facts(c))), c["rust"].as_str().unwrap(), "{}: {} {c}", a.id(), d["name"]);
            }
        }
    }
}

/// The fixture holds every phase, so a rule that never says one of them fails it.
#[test]
fn the_fixture_names_every_phase() {
    let f = fixture("claude");
    let said: Vec<&str> = f["cases"].as_array().unwrap().iter().map(|c| c["phase"].as_str().unwrap()).collect();
    for p in ["working", "waiting", "idle", "unknown"] {
        assert!(said.contains(&p), "no {p} case");
    }
}
