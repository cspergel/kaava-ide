//! Agent teams' contract (the controller plan, M3.1; [`FEATURE_AGENT_TEAMS`]), shared with the
//! frontend through `fixtures/agent_teams_msgs.json`: each entry parses to exactly the value here
//! and serializes back to exactly the entry. A status this build doesn't know is `unknown`.
use kaava_ipc::{
    ClientMsg, FEATURE_AGENT_TEAMS, ServerMsg,
    agent_teams::{AgentTeam, TeamBadFile, TeamMember, TeamTask, TeamTaskStatus},
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/agent_teams_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn task(id: &str, subject: Option<&str>, status: TeamTaskStatus, owner: Option<&str>, blocked_by: &[&str]) -> TeamTask {
    TeamTask { id: id.into(), subject: subject.map(Into::into), status, owner: owner.map(Into::into), blocked_by: blocked_by.iter().map(|s| (*s).to_owned()).collect() }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "agent_teams" => ServerMsg::AgentTeams {
            teams: vec![
                AgentTeam {
                    name: "kaava-demo".into(),
                    session_id: Some(3),
                    members: vec![TeamMember { name: "researcher".into(), agent_type: Some("general-purpose".into()) }, TeamMember { name: "api-worker".into(), agent_type: None }],
                    tasks: vec![
                        task("1", Some("Survey the cache options"), TeamTaskStatus::Completed, Some("researcher"), &[]),
                        task("2", Some("Build the offline API"), TeamTaskStatus::InProgress, Some("api-worker"), &["1"]),
                        task("3", None, TeamTaskStatus::Pending, None, &["2"]),
                        task("5", None, TeamTaskStatus::Unknown, None, &[]),
                    ],
                    dropped: 1,
                    bad: vec![TeamBadFile { file: "tasks/kaava-demo/4.json".into(), why: "not JSON: line 2, column 0".into() }],
                    read_at: 1_795_700_000_000,
                },
                AgentTeam { name: "session-abcdef12".into(), session_id: None, members: vec![], tasks: vec![], dropped: 0, bad: vec![], read_at: 1_795_700_000_000 },
            ],
        },
        "agent_teams_none" => ServerMsg::AgentTeams { teams: vec![] },
        other => panic!("no expected value for {other}"),
    }
}

#[test]
fn the_agent_teams_messages_match_the_shared_fixture_both_ways() {
    for (name, json) in entries("client") {
        let want = match name.as_str() {
            "watch_agent_teams" => ClientMsg::WatchAgentTeams,
            "unwatch_agent_teams" => ClientMsg::UnwatchAgentTeams,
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
    assert_eq!(FEATURE_AGENT_TEAMS, "agent_teams");
    assert_eq!(serde_json::from_value::<TeamTaskStatus>(json!("deleted")).unwrap(), TeamTaskStatus::Unknown, "never guessed");
}
