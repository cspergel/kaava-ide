//! What Kaava's status-line command keeps of Claude Code's status-line JSON (the quota forecaster
//! plan, §2.3): a **whitelist of numbers**, as a typed [`Sample`], so a field not in it cannot be
//! written. The command (`main.rs`) writes one file per session; the supervisor reads them
//! (`kaava-supervisor/src/usage/statusline.rs`).
//!
//! Kept, from the fields the statusline doc lists:
//! - `session_id` (it names the file, so only `[A-Za-z0-9_-]`, at most 128);
//! - `model.id` (a model id's characters only, at most 128);
//! - `rate_limits.five_hour` and `.seven_day` (`used_percentage`, `resets_at`), and
//!   `.spend_limit` (`used_percentage`, `resets_at`, `used_usd`, `limit_usd`, and `period` when it
//!   is `daily`, `weekly` or `monthly`);
//! - `context_window.used_percentage`, `.context_window_size`, `.current_usage`'s four counts;
//! - `cost.total_cost_usd`;
//! - and the time the sample was written.
//!
//! Never kept: `cwd`, `workspace`, `transcript_path`, `session_name`, `prompt_id`, `pr`,
//! `worktree`, `agent`, `output_style`, `vim`, `prompt_cache`, or anything else. Each value is
//! passed on as Claude Code gave it (a window's percentage is not rounded or clamped); a value of
//! the wrong type is left out, never guessed.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The sample file's format.
pub const FORMAT: u32 = 1;
/// The samples' folder under Kaava's state directory (`%LOCALAPPDATA%\Kaava`).
pub const SUBDIR: [&str; 2] = ["usage", "statusline"];
/// The longest stdin the command parses (Claude Code's JSON is a few KB). Longer input is still
/// passed on (`--tee`, `--then`), but no sample is written.
pub const INPUT_MAX: usize = 1 << 20;

/// One status-line run's numbers, for one session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub v: u32,
    /// When the command wrote it, in Unix epoch milliseconds.
    pub at_ms: u64,
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limits: Option<RateLimits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<ContextWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<Cost>,
}

/// `rate_limits`: each window may be absent on its own (the statusline doc).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RateLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<Window>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<Window>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_limit: Option<SpendLimit>,
}

/// A rate-limit window: `used_percentage` (0 to 100) and `resets_at` (Unix epoch seconds).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub used_percentage: f64,
    pub resets_at: u64,
}

/// `rate_limits.spend_limit` (behind a Claude apps gateway): its dollar fields come on their own
/// schedule and may be absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpendLimit {
    pub used_percentage: f64,
    pub resets_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_usd: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<Period>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Daily,
    Weekly,
    Monthly,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextWindow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_percentage: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_usage: Option<CurrentUsage>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CurrentUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_input_tokens: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cost {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_cost_usd: Option<f64>,
}

fn at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(v, |v, k| v.get(k))
}

fn num(v: &Value, path: &[&str]) -> Option<f64> {
    at(v, path)?.as_f64().filter(|f| f.is_finite())
}

fn count(v: &Value, path: &[&str]) -> Option<u64> {
    at(v, path)?.as_u64()
}

/// Epoch seconds: an integer, or a float with no fraction.
fn epoch(v: &Value, path: &[&str]) -> Option<u64> {
    let x = at(v, path)?;
    x.as_u64().or_else(|| x.as_f64().filter(|f| f.is_finite() && *f >= 0.0 && f.fract() == 0.0 && *f < 1e15).map(|f| f as u64))
}

/// A session id that can name a file: `[A-Za-z0-9_-]`, 1 to 128 characters, and not a name
/// Windows keeps for a device (`CON`, `NUL`, `COM1`…).
pub fn valid_session_id(s: &str) -> bool {
    let device = matches!(s.to_ascii_uppercase().as_str(), "CON" | "PRN" | "AUX" | "NUL") || (s.len() == 4 && ["COM", "LPT"].iter().any(|p| s[..3].eq_ignore_ascii_case(p)) && s.as_bytes()[3].is_ascii_digit());
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && !device
}

fn valid_model_id(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.:/@[]".contains(&b))
}

fn window(v: &Value, name: &str) -> Option<Window> {
    Some(Window { used_percentage: num(v, &["rate_limits", name, "used_percentage"])?, resets_at: epoch(v, &["rate_limits", name, "resets_at"])? })
}

/// The sample in Claude Code's status-line JSON `input`, written at `at_ms`; `None` if it is not
/// JSON, is longer than [`INPUT_MAX`], or has no usable `session_id`.
pub fn sample_from(input: &[u8], at_ms: u64) -> Option<Sample> {
    if input.len() > INPUT_MAX {
        return None;
    }
    let v: Value = serde_json::from_slice(input).ok()?;
    let session_id = v.get("session_id")?.as_str().filter(|s| valid_session_id(s))?.to_owned();
    let model_id = at(&v, &["model", "id"]).and_then(Value::as_str).filter(|s| valid_model_id(s)).map(str::to_owned);
    let spend_limit = (|| {
        let s = &["rate_limits", "spend_limit"];
        let sub = |k: &'static str| [s[0], s[1], k];
        Some(SpendLimit {
            used_percentage: num(&v, &sub("used_percentage"))?,
            resets_at: epoch(&v, &sub("resets_at"))?,
            used_usd: num(&v, &sub("used_usd")),
            limit_usd: num(&v, &sub("limit_usd")),
            period: match at(&v, &sub("period")).and_then(Value::as_str) {
                Some("daily") => Some(Period::Daily),
                Some("weekly") => Some(Period::Weekly),
                Some("monthly") => Some(Period::Monthly),
                _ => None,
            },
        })
    })();
    let rate_limits = RateLimits { five_hour: window(&v, "five_hour"), seven_day: window(&v, "seven_day"), spend_limit };
    let usage = |k: &str| count(&v, &["context_window", "current_usage", k]);
    let current_usage = CurrentUsage {
        input_tokens: usage("input_tokens"),
        output_tokens: usage("output_tokens"),
        cache_creation_input_tokens: usage("cache_creation_input_tokens"),
        cache_read_input_tokens: usage("cache_read_input_tokens"),
    };
    let context_window = ContextWindow {
        used_percentage: num(&v, &["context_window", "used_percentage"]),
        context_window_size: count(&v, &["context_window", "context_window_size"]),
        current_usage: (current_usage != CurrentUsage::default()).then_some(current_usage),
    };
    let cost = Cost { total_cost_usd: num(&v, &["cost", "total_cost_usd"]) };
    Some(Sample {
        v: FORMAT,
        at_ms,
        session_id,
        model_id,
        rate_limits: (rate_limits != RateLimits::default()).then_some(rate_limits),
        context_window: (context_window != ContextWindow::default()).then_some(context_window),
        cost: (cost != Cost::default()).then_some(cost),
    })
}

/// The sample's file in `dir`: `<session_id>.json`.
pub fn sample_path(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(format!("{session_id}.json"))
}

/// Writes `s` to [`sample_path`] through a temporary file in the same folder and a rename, so a
/// reader sees the old sample or the new one, never part of one. Makes `dir` if it is missing.
pub fn write_sample(dir: &Path, s: &Sample) -> io::Result<PathBuf> {
    if !valid_session_id(&s.session_id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "session id"));
    }
    std::fs::create_dir_all(dir)?;
    let path = sample_path(dir, &s.session_id);
    let tmp = dir.join(format!("{}.{}.tmp", s.session_id, std::process::id()));
    let bytes = serde_json::to_vec(s).map_err(io::Error::other)?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(path)
}

/// The samples' folder for the user's own Kaava: `%LOCALAPPDATA%\Kaava\usage\statusline`.
pub fn default_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?;
    Some(SUBDIR.iter().fold(PathBuf::from(base).join("Kaava"), |p, s| p.join(s)))
}

/// A sample file's contents, if it is one (format [`FORMAT`], only the whitelist's keys).
pub fn parse_sample(bytes: &[u8]) -> Option<Sample> {
    serde_json::from_slice::<Sample>(bytes).ok().filter(|s| s.v == FORMAT && valid_session_id(&s.session_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(v: Value) -> Option<Sample> {
        sample_from(v.to_string().as_bytes(), 7)
    }

    #[test]
    fn a_session_id_is_a_plain_name_of_128_characters_at_most() {
        assert!(valid_session_id(&"a".repeat(128)));
        assert!(!valid_session_id(&"a".repeat(129)));
        assert!(valid_session_id("3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13"));
        for bad in ["", "a.b", "a/b", "a\\b", "..", "ü", "con", "NUL", "com1", "Lpt9"] {
            assert!(!valid_session_id(bad), "{bad}");
        }
        assert!(valid_session_id("com") && valid_session_id("COM10") && valid_session_id("console"));
    }

    #[test]
    fn input_longer_than_the_cap_is_not_parsed() {
        let base = serde_json::json!({ "session_id": "s" }).to_string();
        let at_cap = format!("{base}{}", " ".repeat(INPUT_MAX - base.len()));
        assert!(sample_from(at_cap.as_bytes(), 1).is_some(), "exactly the cap: parsed");
        let over = format!("{at_cap} ");
        assert!(sample_from(over.as_bytes(), 1).is_none(), "one byte over: not");
    }

    #[test]
    fn a_value_of_the_wrong_type_is_left_out_not_guessed() {
        let s = sample(serde_json::json!({
            "session_id": "s",
            "model": { "id": "claude opus" },
            "rate_limits": {
                "five_hour": { "used_percentage": "23", "resets_at": 1 },
                "seven_day": { "used_percentage": 41.2, "resets_at": 1796457600.5 },
                "spend_limit": { "used_percentage": 3, "resets_at": 9, "period": "yearly", "used_usd": "1" }
            },
            "context_window": { "used_percentage": null, "context_window_size": -1, "current_usage": null },
            "cost": { "total_cost_usd": "free" }
        }))
        .unwrap();
        assert_eq!(s.model_id, None, "a space is not in a model id");
        let r = s.rate_limits.unwrap();
        assert_eq!(r.five_hour, None, "a string percentage");
        assert_eq!(r.seven_day, None, "a reset time with a fraction");
        assert_eq!(r.spend_limit, Some(SpendLimit { used_percentage: 3.0, resets_at: 9, used_usd: None, limit_usd: None, period: None }));
        assert_eq!(s.context_window, None);
        assert_eq!(s.cost, None);
        let s = sample(serde_json::json!({ "session_id": "s", "rate_limits": { "seven_day": { "used_percentage": 100.0, "resets_at": 1796457600.0 } } })).unwrap();
        assert_eq!(s.rate_limits.unwrap().seven_day, Some(Window { used_percentage: 100.0, resets_at: 1_796_457_600 }), "a whole float is a time");
    }

    #[test]
    fn no_rate_limits_is_a_sample_without_them() {
        let s = sample(serde_json::json!({ "session_id": "s", "context_window": { "used_percentage": 8 } })).unwrap();
        assert_eq!(s.rate_limits, None);
        assert_eq!(s.context_window.unwrap().used_percentage, Some(8.0));
        assert_eq!(s.at_ms, 7);
        assert!(sample(serde_json::json!({ "rate_limits": {} })).is_none(), "no session id: nothing");
        assert!(sample_from(b"{not json", 1).is_none());
    }

    #[test]
    fn a_sample_file_has_the_whitelist_and_this_format_only() {
        let good = r#"{"v":1,"at_ms":5,"session_id":"s","rate_limits":{"five_hour":{"used_percentage":1.5,"resets_at":9}}}"#;
        assert!(parse_sample(good.as_bytes()).is_some());
        assert!(parse_sample(good.replace(r#""v":1"#, r#""v":2"#).as_bytes()).is_none(), "another format");
        assert!(parse_sample(good.replace(r#""at_ms":5"#, r#""at_ms":5,"cwd":"C:/x""#).as_bytes()).is_none(), "a key not in the whitelist");
        assert!(parse_sample(good.replace(r#""resets_at":9"#, r#""resets_at":9,"x":1"#).as_bytes()).is_none(), "nor nested");
    }

    #[test]
    fn a_write_replaces_the_sample_whole_and_leaves_no_temporary() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path().join("a").join("b");
        let mut s = sample(serde_json::json!({ "session_id": "s1" })).unwrap();
        let p = write_sample(&d, &s).unwrap();
        s.at_ms = 99;
        assert_eq!(write_sample(&d, &s).unwrap(), p);
        assert_eq!(parse_sample(&std::fs::read(&p).unwrap()), Some(s.clone()));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        s.session_id = "../s2".into();
        assert!(write_sample(&d, &s).is_err());
    }
}
