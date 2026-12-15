//! Missions' messages (kaava-native docs/PLAN-next-stretch.md, Step 2): each reads as written, an
//! added field is ignored, and a title source this build does not know reads as `Unknown`.
use kaava_ipc::{
    ClientMsg, ServerMsg,
    missions::{MissionInfo, TitleFrom},
};
use serde_json::json;

#[test]
fn a_mission_reads_as_written_with_its_title_only() {
    let m = ServerMsg::Mission(MissionInfo { id: 3, title: "Resume after restart".into(), title_from: TitleFrom::Model, leads: vec![4, 9], started_at: 10, last_at: 20, turns: 2, agents: 5, naming: false });
    let v = serde_json::to_value(&m).unwrap();
    assert_eq!(v, json!({"type": "mission", "id": 3, "title": "Resume after restart", "title_from": "model", "leads": [4, 9], "started_at": 10, "last_at": 20, "turns": 2, "agents": 5}));
    assert_eq!(serde_json::from_value::<ServerMsg>(v).unwrap(), m);
    let gone = serde_json::to_value(ServerMsg::MissionGone { id: 3 }).unwrap();
    assert_eq!(gone, json!({"type": "mission_gone", "id": 3}));
}

#[test]
fn a_later_field_is_ignored_and_an_unknown_source_reads_as_unknown() {
    let v = json!({"type": "mission", "id": 1, "title": "x", "title_from": "oracle", "added_later": [1], "naming": true});
    let ServerMsg::Mission(m) = serde_json::from_value::<ServerMsg>(v).unwrap() else { panic!() };
    assert_eq!((m.title_from, m.naming, m.leads.len()), (TitleFrom::Unknown, true, 0));
}

#[test]
fn the_client_messages_read_as_written() {
    for (v, want) in [
        (json!({"type": "watch_missions"}), ClientMsg::WatchMissions),
        (json!({"type": "rename_mission", "id": 2, "title": "Mine"}), ClientMsg::RenameMission { id: 2, title: "Mine".into() }),
        (json!({"type": "merge_missions", "from": 2, "into": 1}), ClientMsg::MergeMissions { from: 2, into: 1 }),
        (json!({"type": "split_mission", "session_id": 7}), ClientMsg::SplitMission { session_id: 7 }),
    ] {
        assert_eq!(serde_json::from_value::<ClientMsg>(v).unwrap(), want);
    }
}
