//! The quota forecaster's messages' contract ([`FEATURE_USAGE`]), shared with the frontend
//! (`apps/desktop/src/usage.test.ts`) through `fixtures/usage_msgs.json`: each entry parses to
//! exactly the value here, and that value serializes to exactly the entry. In a file of its own,
//! so the other fixture files' counts stay as they are.
use kaava_ipc::{
    CeilingFrom, ClientMsg, FEATURE_USAGE, HitWindow, NoForecast, OtherKind, OtherUsage, ServerMsg, SessionUsage, StatuslineSnippet, USAGE_SETTINGS, UsageCeiling, UsageExact, UsageForecast, UsageHit, UsageSettings, UsageSource, UsageState, UsageUnit, UsageWarn, UsageWindow,
};
use serde_json::{Value, json};

fn entries(side: &str) -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/usage_msgs.json")).unwrap();
    raw[side].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap().to_owned(), e["json"].clone())).collect()
}

fn client(name: &str) -> ClientMsg {
    match name {
        "watch_usage" => ClientMsg::WatchUsage,
        "set_usage_ceiling" => ClientMsg::SetUsageSetting { key: "ceiling_5h_usd".into(), value: "18.5".into() },
        "clear_usage_ceiling" => ClientMsg::SetUsageSetting { key: "ceiling_5h_tokens".into(), value: String::new() },
        "statusline_snippet" => ClientMsg::StatuslineSnippet,
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

const AT: u64 = 1_795_702_440_000;

fn window(source: UsageSource) -> UsageWindow {
    UsageWindow {
        source,
        level_pct: None,
        as_of: None,
        level_cost_eq: 18.4,
        level_tokens: 3_100_000,
        resets_at: Some(1_795_712_040_000),
        start_est: Some(1_795_694_040_000),
        ceiling: None,
        unit: UsageUnit::Pct,
        pace_5m: None,
        pace_15m: None,
        tokens_per_min_15m: 22_000.0,
        idle: false,
        forecast: None,
        no_forecast: None,
        warn: UsageWarn::None,
        hit: None,
        unpriced_models: Vec::new(),
    }
}

fn session(session_id: u32, tokens_window: u64, cost_eq_window: f64, pace_15m: f64, share_15m: f64) -> SessionUsage {
    SessionUsage { session_id, tokens_window, cost_eq_window, pace_15m, share_15m, context_pct: None, cost_usd_cc: None, limit_hit_at: None }
}

fn usage(u: UsageState) -> ServerMsg {
    ServerMsg::Usage { usage: Box::new(u) }
}

fn server(name: &str) -> ServerMsg {
    match name {
        "usage_estimate_no_ceiling" => usage(UsageState {
            at: AT,
            five_hour: UsageWindow { no_forecast: Some(NoForecast::NoCeiling), ..window(UsageSource::Estimate) },
            seven_day: None,
            sessions: vec![session(1, 310_000, 4.25, 12_000.0, 0.48), session(3, 120_000, 1.5, 0.0, 0.0)],
            other: OtherUsage { tokens_window: 900_000, cost_eq_window: 3.1, share_15m: 0.52, kinds: vec![OtherKind::Background] },
            share_unit: UsageUnit::CostEq,
            exact: UsageExact::default(),
            settings: UsageSettings::default(),
            codex: None,
        }),
        "usage_exact_soon" => usage(UsageState {
            at: AT,
            five_hour: UsageWindow {
                level_pct: Some(62.0),
                as_of: Some(1_795_702_400_000),
                resets_at: Some(1_795_710_000_000),
                start_est: Some(1_795_692_000_000),
                pace_5m: Some(0.9),
                pace_15m: Some(0.8),
                forecast: Some(UsageForecast { at: 1_795_705_200_000, from: 1_795_704_300_000, to: 1_795_705_200_000, before_reset: true }),
                warn: UsageWarn::Soon,
                ..window(UsageSource::ClaudeCode)
            },
            seven_day: Some(UsageWindow {
                level_pct: Some(41.0),
                as_of: Some(1_795_702_400_000),
                level_cost_eq: 0.0,
                level_tokens: 0,
                resets_at: Some(1_796_029_200_000),
                start_est: None,
                tokens_per_min_15m: 0.0,
                ..window(UsageSource::ClaudeCode)
            }),
            sessions: vec![SessionUsage { context_pct: Some(78.0), cost_usd_cc: Some(3.91), ..session(2, 310_000, 4.25, 12_000.0, 1.0) }],
            other: OtherUsage::default(),
            share_unit: UsageUnit::CostEq,
            exact: UsageExact { on: true, last_sample_at: Some(1_795_702_400_000) },
            settings: UsageSettings { ceiling_5h_tokens: Some(4_000_000), warn_minutes_soon: 45, warn_minutes_imminent: 15, warn_pct: 85.0, ..UsageSettings::default() },
            codex: None,
        }),
        "usage_learned_hit" => usage(UsageState {
            at: AT,
            five_hour: UsageWindow {
                level_cost_eq: 30.0,
                level_tokens: 5_000_000,
                ceiling: Some(UsageCeiling { cost_eq: Some(30.0), tokens: Some(5_000_000), from: CeilingFrom::Learned, learned_at: Some(1_795_100_000_000) }),
                unit: UsageUnit::CostEq,
                pace_5m: Some(0.0),
                pace_15m: Some(0.1),
                tokens_per_min_15m: 400.0,
                forecast: Some(UsageForecast { at: AT, from: AT, to: AT, before_reset: true }),
                warn: UsageWarn::Hit,
                hit: Some(UsageHit { at: 1_795_702_402_000, window: HitWindow::SevenDay, resets_at: Some(1_796_029_200_000) }),
                unpriced_models: vec!["claude-new-9".into()],
                ..window(UsageSource::Estimate)
            },
            seven_day: None,
            sessions: vec![SessionUsage { limit_hit_at: Some(1_795_702_402_000), ..session(u32::MAX, 42_310, 0.27, 0.0, 0.0) }],
            other: OtherUsage { tokens_window: 1, cost_eq_window: 0.0, share_15m: 0.0, kinds: vec![OtherKind::OtherTerminal, OtherKind::Background, OtherKind::EndedTab] },
            share_unit: UsageUnit::Tokens,
            exact: UsageExact { on: false, last_sample_at: Some(1_795_600_000_000) },
            settings: UsageSettings { ceiling_5h_usd: Some(18.5), ..UsageSettings::default() },
            codex: None,
        }),
        "statusline_snippet" => ServerMsg::StatuslineSnippet {
            snippet: Box::new(StatuslineSnippet {
                entry: Some(r#""statusLine": {"type":"command","command":"'C:/Program Files/Kaava/kaava-statusline.exe' --tee | bash ~/.claude/line.sh"}"#.into()),
                command: Some("'C:/Program Files/Kaava/kaava-statusline.exe' --tee | bash ~/.claude/line.sh".into()),
                existing_command: Some("~/.claude/line.sh".into()),
                installed_path: "C:/Program Files/Kaava/kaava-statusline.exe".into(),
                already: false,
                note: None,
            }),
        },
        "statusline_snippet_refused" => ServerMsg::StatuslineSnippet {
            snippet: Box::new(StatuslineSnippet {
                entry: None,
                command: None,
                existing_command: Some("Get-Date | Out-String".into()),
                installed_path: "C:/Kaava/kaava-statusline.exe".into(),
                already: false,
                note: Some("Your status line uses PowerShell syntax that Kaava can't chain without changing it.".into()),
            }),
        },
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn the_usage_messages_match_the_shared_fixture_both_ways() {
    assert_eq!(FEATURE_USAGE, "usage");
    assert_eq!(USAGE_SETTINGS, ["ceiling_5h_usd", "ceiling_5h_tokens", "warn_minutes_soon", "warn_minutes_imminent", "warn_pct"]);
    let (c, s) = (entries("client"), entries("server"));
    assert_eq!((c.len(), s.len()), (4, 5));
    for (name, j) in c {
        assert_eq!(serde_json::from_value::<ClientMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), client(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(client(&name)).unwrap(), j, "{name}: serialize");
    }
    for (name, j) in s {
        assert_eq!(serde_json::from_value::<ServerMsg>(j.clone()).unwrap_or_else(|e| panic!("{name}: {e}")), server(&name), "{name}: parse");
        assert_eq!(serde_json::to_value(server(&name)).unwrap(), j, "{name}: serialize");
    }
}

/// An unknown source is refused (a client never guesses what a number means), and so is a session
/// id out of range. A warning or a kind this build doesn't know reads as `unknown` (the
/// forward compatibility, crate docs: both were refused).
#[test]
fn an_unknown_word_or_a_bad_id_is_refused() {
    let (_, good) = entries("server").into_iter().find(|(n, _)| n == "usage_estimate_no_ceiling").unwrap();
    assert!(serde_json::from_value::<ServerMsg>(good.clone()).is_ok());
    let refused = |edit: &dyn Fn(&mut Value)| {
        let mut j = good.clone();
        edit(&mut j);
        serde_json::from_value::<ServerMsg>(j).is_err()
    };
    assert!(refused(&|j| j["usage"]["five_hour"]["source"] = json!("guess")));
    let mut j = good.clone();
    j["usage"]["five_hour"]["warn"] = json!("panic");
    j["usage"]["other"]["kinds"] = json!(["phone"]);
    let ServerMsg::Usage { usage } = serde_json::from_value::<ServerMsg>(j).unwrap() else { panic!("not a usage") };
    assert_eq!((usage.five_hour.warn, usage.other.kinds), (kaava_ipc::UsageWarn::Unknown, vec![kaava_ipc::OtherKind::Unknown]));
    assert!(refused(&|j| j["usage"]["sessions"][0]["session_id"] = json!(-1)));
    assert!(refused(&|j| j["usage"]["sessions"][0]["session_id"] = json!(4_294_967_296u64)));
    assert!(!refused(&|j| j["usage"]["sessions"][0]["session_id"] = json!(4_294_967_295u64)), "u32::MAX is a session id");
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "set_usage_setting", "key": "warn_pct"})).is_err(), "value is required");
}
