//! The timeline messages' contract ([`FEATURE_TIMELINE`]; the review cards plan, §4), shared with
//! the frontend through `fixtures/timeline_msgs.json`: each entry parses to exactly the value here,
//! and that value serializes to exactly the entry. In a file of their own, so the other fixture
//! files' counts stay as they are.
use kaava_ipc::{ClientMsg, Dirty, FEATURE_TIMELINE, GitFile, GitPoint, PeekColour, PeekRun, PeekScreen, PeekStyle, ServerMsg, TimelineEvent, TimelineFrame, TimelineGit, TimelineKind};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/timeline_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "timeline_open" => ClientMsg::TimelineOpen { session_id: 2 },
        "timeline_at_both" => ClientMsg::TimelineAt { session_id: 2, frame: Some(7), git: Some(3) },
        "timeline_at_frame" => ClientMsg::TimelineAt { session_id: 2, frame: Some(1), git: None },
        "timeline_close" => ClientMsg::TimelineClose { session_id: 2 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn ev(at: u64, kind: TimelineKind, reference: u64) -> TimelineEvent {
    TimelineEvent { at, kind, reference }
}

fn server(name: &str) -> ServerMsg {
    use TimelineKind::*;
    const T: u64 = 1_764_166_200_000;
    match name {
        "timeline" => ServerMsg::Timeline {
            session_id: 2,
            events: vec![ev(T, Prompt, 1), ev(T + 30_000, Status, 1), ev(T + 60_000, Frame, 2), ev(T + 90_000, Commit, 2), ev(T + 100_000, NeedsYou, 3), ev(T + 200_000, TurnEnd, 4), ev(T + 300_000, Exit, 5)],
            earlier: 0,
        },
        "timeline_empty" => ServerMsg::Timeline { session_id: 9, events: vec![], earlier: 12 },
        "timeline_event" => ServerMsg::TimelineEvent { session_id: 2, event: ev(T + 400_000, TurnEnd, 6) },
        "timeline_at" => ServerMsg::TimelineAt {
            session_id: 2,
            frame: Some(TimelineFrame {
                reference: 4,
                at: T + 200_000,
                kind: TurnEnd,
                screen: Box::new(PeekScreen {
                    cols: 20,
                    rows: 2,
                    alt: false,
                    cursor: Some([2, 1]),
                    styles: vec![PeekStyle(PeekColour::Default, PeekColour::Default, 0), PeekStyle(PeekColour::Index(1), PeekColour::Default, 1)],
                    lines: vec![vec![PeekRun(0, 4, 1, "done".into())], vec![PeekRun(0, 2, 0, "> ".into())]],
                }),
            }),
            git: Some(TimelineGit {
                reference: 2,
                at: T + 90_000,
                point: GitPoint {
                    head: Some("a1b2c3d".into()),
                    branch: Some("main".into()),
                    commits: Some(2),
                    dirty: Some(Dirty { changed: 4, staged: 0, modified: 3, untracked: 1, conflicted: 0 }),
                    files: Some(vec![
                        GitFile { path: "src/reader/progress.ts".into(), old_path: None, added: Some(88), removed: Some(20) },
                        GitFile { path: "src/b.ts".into(), old_path: Some("src/a.ts".into()), added: Some(0), removed: Some(0) },
                        GitFile { path: "img/logo.png".into(), ..GitFile::default() },
                    ]),
                    more: 17,
                },
            }),
        },
        "timeline_at_counts" => ServerMsg::TimelineAt {
            session_id: 2,
            frame: None,
            git: Some(TimelineGit { reference: 1, at: T + 30_000, point: GitPoint { head: Some("9e6ccc4".into()), dirty: Some(Dirty { changed: 1, modified: 1, ..Dirty::default() }), ..GitPoint::default() } }),
        },
        "timeline_at_gone" => ServerMsg::TimelineAt { session_id: 2, frame: None, git: None },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn timeline_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 4);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn timeline_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 6);
    for (name, json) in fx {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

/// Bad values never parse: a negative or text time or ref, a missing
/// session, a frame without its screen, a negative count.
#[test]
fn a_bad_timeline_message_is_rejected() {
    let good = entries("server").into_iter().find(|(n, _)| n == "timeline_at").unwrap().1;
    assert!(serde_json::from_value::<ServerMsg>(good.clone()).is_ok());
    // A kind this build doesn't know reads as `unknown` (the forward compatibility, crate docs: it was in this list).
    let mut m = good.clone();
    m["frame"]["kind"] = json!("commit_ish");
    assert!(matches!(serde_json::from_value::<ServerMsg>(m).unwrap(), ServerMsg::TimelineAt { frame: Some(f), .. } if f.kind == kaava_ipc::TimelineKind::Unknown));
    for (ptr, bad) in [("/frame/ref", json!(-1)), ("/frame/at", json!("now")), ("/git/point/more", json!(-2)), ("/git/point/files/0/added", json!(-1)), ("/frame/screen/cols", json!(-1))] {
        let mut m = good.clone();
        *m.pointer_mut(ptr).unwrap() = bad.clone();
        assert!(serde_json::from_value::<ServerMsg>(m).is_err(), "{ptr}: {bad}");
    }
    let mut m = good.clone();
    m["frame"].as_object_mut().unwrap().remove("screen");
    assert!(serde_json::from_value::<ServerMsg>(m).is_err(), "a frame with no screen");
    for bad in [
        json!({"type": "timeline", "events": []}),
        json!({"type": "timeline_event", "session_id": 2, "event": {"at": 1, "kind": "frame"}}),
    ] {
        assert!(serde_json::from_value::<ServerMsg>(bad.clone()).is_err(), "{bad}");
    }
    // An event of a kind this build doesn't know is kept as `unknown` (the forward compatibility,
    // crate docs: it was in the list above).
    let m = serde_json::from_value::<ServerMsg>(json!({"type": "timeline", "session_id": 2, "events": [{"at": 1, "kind": "tool", "ref": 1}]})).unwrap();
    assert!(matches!(m, ServerMsg::Timeline { events, .. } if events.len() == 1 && events[0].kind == kaava_ipc::TimelineKind::Unknown));
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "timeline_open"})).is_err());
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "timeline_at", "session_id": 2, "frame": -1})).is_err());
}

/// Each kind names its track: frames for the screen's triggers, git points for `commit` and `status`.
#[test]
fn a_kind_names_its_track() {
    use TimelineKind::*;
    let frames: Vec<bool> = [TurnEnd, NeedsYou, Prompt, Frame, Exit, Commit, Status].iter().map(|k| k.is_frame()).collect();
    assert_eq!(frames, [true, true, true, true, true, false, false]);
}

/// A client from before the timeline skips its messages instead of failing on the stream: they
/// are additive, sent only to a client that asked (`timeline_open`, `timeline_at`).
#[test]
fn an_older_client_ignores_the_timeline_messages() {
    #[derive(serde::Deserialize, Debug)]
    #[serde(tag = "type", rename_all = "snake_case")]
    enum Old {
        Welcome {},
        #[serde(other)]
        Unknown,
    }
    for (_, json) in entries("server") {
        assert!(matches!(serde_json::from_value::<Old>(json).unwrap(), Old::Unknown));
    }
}

#[test]
fn the_feature_is_called_timeline() {
    assert_eq!(FEATURE_TIMELINE, "timeline");
}
