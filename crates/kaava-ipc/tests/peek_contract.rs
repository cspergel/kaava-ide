//! Peek's messages' contract ([`FEATURE_PEEK`]), shared with the frontend
//! (`apps/desktop/src/peek.test.ts`) through `fixtures/peek_msgs.json`: each entry parses to exactly
//! the value here, and that value serializes to exactly the entry. In a file of their own, so the
//! other fixture files' counts stay as they are.
use kaava_ipc::{ClientMsg, FEATURE_PEEK, PeekColour, PeekRun, PeekScreen, PeekStyle, ServerMsg};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/peek_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "peek_start" => ClientMsg::PeekStart { session_id: 3, fps: 4 },
        "peek_start_tile" => ClientMsg::PeekStart { session_id: u32::MAX, fps: 2 },
        "peek_stop" => ClientMsg::PeekStop { session_id: 3 },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

fn run(col: u16, cells: u16, style: u32, text: &str) -> PeekRun {
    PeekRun(col, cells, style, text.into())
}

fn server(name: &str) -> ServerMsg {
    use PeekColour::*;
    let peek = |session_id, s: PeekScreen| ServerMsg::Peek { session_id, screen: Box::new(s) };
    match name {
        "peek" => peek(
            3,
            PeekScreen {
                cols: 20,
                rows: 3,
                alt: false,
                cursor: Some([5, 1]),
                styles: vec![PeekStyle(Default, Default, 0), PeekStyle(Index(1), Default, 1), PeekStyle(Rgb(1, 2, 255), Index(255), 16), PeekStyle(Default, Index(4), 0)],
                lines: vec![vec![run(0, 2, 0, "ab"), run(2, 3, 1, "RED"), run(6, 1, 2, "x")], vec![run(0, 3, 0, "日e\u{301}"), run(3, 2, 3, "  ")], vec![]],
            },
        ),
        "peek_alt" => peek(u32::MAX, PeekScreen { cols: 1000, rows: 1, alt: true, cursor: None, styles: vec![PeekStyle(Index(7), Index(0), 127)], lines: vec![vec![run(999, 1, 0, "z")]] }),
        "peek_blank" => peek(1, PeekScreen { cols: 80, rows: 2, alt: false, cursor: None, styles: vec![], lines: vec![vec![], vec![]] }),
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn peek_client_messages_match_the_fixture_both_ways() {
    let fx = entries("client");
    assert_eq!(fx.len(), 3);
    for (name, json) in fx {
        let want = client(&name);
        assert_eq!(serde_json::from_value::<ClientMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn peek_server_messages_match_the_fixture_both_ways() {
    let fx = entries("server");
    assert_eq!(fx.len(), 3);
    for (name, json) in fx {
        let want = server(&name);
        assert_eq!(serde_json::from_value::<ServerMsg>(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

/// A colour is exactly `null`, 0-255 or a lowercase `#rrggbb` (the boundaries: 255 and `#ffffff`
/// parse; 256, -1, `#fffffff`, `#FFFFFF`, `fff` and an object do not).
#[test]
fn a_colour_is_null_an_index_or_rgb_and_nothing_else() {
    let parse = |v: Value| serde_json::from_value::<PeekColour>(v);
    assert_eq!(parse(json!(null)).unwrap(), PeekColour::Default);
    assert_eq!(parse(json!(0)).unwrap(), PeekColour::Index(0));
    assert_eq!(parse(json!(255)).unwrap(), PeekColour::Index(255));
    assert_eq!(parse(json!("#ffffff")).unwrap(), PeekColour::Rgb(255, 255, 255));
    assert_eq!(parse(json!("#000a10")).unwrap(), PeekColour::Rgb(0, 10, 16));
    for bad in [json!(256), json!(-1), json!(1.5), json!("#fffffff"), json!("#fffff"), json!("#FFFFFF"), json!("ffffff"), json!("#gggggg"), json!({}), json!([1])] {
        assert!(parse(bad.clone()).is_err(), "{bad}");
    }
    assert_eq!(serde_json::to_value(PeekColour::Rgb(1, 2, 255)).unwrap(), json!("#0102ff"));
}

/// Bad shapes never parse: a run that is not 4 items, a negative column, a text that is not one,
/// a style of 2 items.
#[test]
fn a_bad_screen_is_rejected() {
    let good = entries("server").into_iter().find(|(n, _)| n == "peek").unwrap().1;
    assert!(serde_json::from_value::<ServerMsg>(good.clone()).is_ok());
    for (ptr, bad) in [
        ("/screen/lines/0/0", json!([0, 2, 0])),
        ("/screen/lines/0/0/0", json!(-1)),
        ("/screen/lines/0/0/3", json!(5)),
        ("/screen/styles/0", json!([null, null])),
        ("/screen/cursor", json!([1])),
        ("/screen/cols", json!(65536)),
    ] {
        let mut m = good.clone();
        *m.pointer_mut(ptr).unwrap() = bad.clone();
        assert!(serde_json::from_value::<ServerMsg>(m).is_err(), "{ptr}: {bad}");
    }
}

/// A run's `Debug` never shows a screen's text.
#[test]
fn a_runs_debug_never_shows_the_screen() {
    assert!(!format!("{:?}", run(0, 6, 0, "secret")).contains("secret"));
}

/// The feature's name, as `welcome` lists it.
#[test]
fn the_feature_is_called_peek() {
    assert_eq!(FEATURE_PEEK, "peek");
}
