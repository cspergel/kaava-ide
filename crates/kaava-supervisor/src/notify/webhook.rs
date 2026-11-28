//! The webhook (B4): one POST of a JSON body to a URL the user entered (HTTPS; plain `http` only to
//! this PC), with an optional secret header (its value from the key store). The URL itself is kept
//! in the key store too: Slack's and Discord's carry their secret in the path. What a client is
//! shown of it is its host.
//!
//! **The body's schema, `kaava.push/1`** (documented in `docs/plans/2026-11-27-phone-companion.md`,
//! Part 1's As built), its keys in this order:
//!
//! | key | always | what |
//! |---|---|---|
//! | `schema` | yes | `"kaava.push/1"` |
//! | `event` | yes | `"done"`, `"needs_you"`, `"failed"` or `"test"` |
//! | `at` | yes | when, Unix ms |
//! | `level` | yes | `"minimal"`, `"summary"` or `"detailed"` |
//! | `title` | yes | `"Kaava"` |
//! | `text` | yes | the whole line, "App · S02 Done" and the level's additions (Slack reads `text`) |
//! | `content` | yes | the same line (Discord reads `content`) |
//! | `project` | not for a test | the project's name (its folder's last segment) |
//! | `tab` | when the desktop has a chip | `"S02"` |
//! | `files` | Summary and Detailed | how many files its agents edited |
//! | `tests` | Summary and Detailed, when a run printed counts | `{ "passed": n, "failed": n }` |
//! | `file_names` | Detailed, when there are any | up to 5 file names, never their folders |
//!
//! No other key, at any level (gate N2). No HMAC signature: the plan names none; the secret
//! header is the receiver's check.

use kaava_ipc::{PushLevel, TriggerKind};

use super::{
    egress::Request,
    levels::{Event, Message},
};

pub const SCHEMA: &str = "kaava.push/1";

/// The secret header's default name.
pub const DEFAULT_HEADER: &str = "Authorization";

/// Why `name` can't be the secret header: a token of letters, digits and `-`, 1 to 64, and not one
/// the request sets itself.
pub fn check_header(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name.len() > 64 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("a header name is 1 to 64 letters, digits or dashes");
    }
    let lower = name.to_ascii_lowercase();
    if ["host", "content-length", "content-type", "transfer-encoding", "connection", "user-agent", "te", "upgrade"].contains(&lower.as_str()) {
        return Err("that header is set by the request itself");
    }
    Ok(())
}

fn event_name(e: Event) -> &'static str {
    match e {
        Event::Trigger(TriggerKind::Done) => "done",
        Event::Trigger(TriggerKind::NeedsYou) => "needs_you",
        Event::Trigger(TriggerKind::Failed) => "failed",
        // Never raised here (only a newer supervisor's word reads as it).
        Event::Trigger(TriggerKind::Unknown) => "unknown",
        Event::Test => "test",
    }
}

fn level_name(l: PushLevel) -> &'static str {
    match l {
        PushLevel::Minimal => "minimal",
        PushLevel::Summary => "summary",
        PushLevel::Detailed => "detailed",
    }
}

/// The body for `m` at `at`: the bytes the preview shows, its keys in the documented order.
pub fn body(m: &Message, at: u64) -> String {
    let s = |v: &str| serde_json::Value::from(v).to_string();
    let mut out = format!(
        r#"{{"schema":{},"event":{},"at":{at},"level":{},"title":{},"text":{},"content":{}"#,
        s(SCHEMA),
        s(event_name(m.event)),
        s(level_name(m.level)),
        s(m.title),
        s(&m.text),
        s(&m.text)
    );
    if m.event != Event::Test {
        out.push_str(&format!(r#","project":{}"#, s(&m.project)));
        if let Some(tab) = &m.tab {
            out.push_str(&format!(r#","tab":{}"#, s(tab)));
        }
    }
    if let Some(n) = m.files {
        out.push_str(&format!(r#","files":{n}"#));
    }
    if let Some((passed, failed)) = m.tests {
        out.push_str(&format!(r#","tests":{{"passed":{passed},"failed":{failed}}}"#));
    }
    if !m.names.is_empty() {
        out.push_str(&format!(r#","file_names":{}"#, serde_json::Value::from(m.names.clone())));
    }
    out.push('}');
    out
}

/// The request to `url`, with the secret header `header: value` if a value is set (the header's
/// name [`DEFAULT_HEADER`] if none was saved).
pub fn request(url: &super::egress::Url, m: &Message, at: u64, header: Option<&str>, value: Option<crate::environment::SecretValue>) -> Request {
    let secret = match (header.or(Some(DEFAULT_HEADER)), value) {
        (Some(h), Some(v)) if check_header(h).is_ok() => Some((h.to_owned(), v)),
        _ => None,
    };
    Request { url: url.clone(), content_type: "application/json", headers: Vec::new(), secret, body: body(m, at).into_bytes() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::levels::{Facts, message, sample};

    const AT: u64 = 1_795_700_000_000;

    /// N2's golden bodies: exactly the schema's keys for each level, in order.
    #[test]
    fn golden_bodies() {
        let done = Event::Trigger(TriggerKind::Done);
        assert_eq!(
            body(&message(done, &sample(), PushLevel::Minimal), AT),
            r#"{"schema":"kaava.push/1","event":"done","at":1795700000000,"level":"minimal","title":"Kaava","text":"App · S02 Done","content":"App · S02 Done","project":"App","tab":"S02"}"#
        );
        assert_eq!(
            body(&message(done, &sample(), PushLevel::Summary), AT),
            r#"{"schema":"kaava.push/1","event":"done","at":1795700000000,"level":"summary","title":"Kaava","text":"App · S02 Done · 3 files · Tests 12 passed","content":"App · S02 Done · 3 files · Tests 12 passed","project":"App","tab":"S02","files":3,"tests":{"passed":12,"failed":0}}"#
        );
        assert_eq!(
            body(&message(done, &sample(), PushLevel::Detailed), AT),
            r#"{"schema":"kaava.push/1","event":"done","at":1795700000000,"level":"detailed","title":"Kaava","text":"App · S02 Done · 3 files · Tests 12 passed · main.rs, lib.rs, README.md","content":"App · S02 Done · 3 files · Tests 12 passed · main.rs, lib.rs, README.md","project":"App","tab":"S02","files":3,"tests":{"passed":12,"failed":0},"file_names":["main.rs","lib.rs","README.md"]}"#
        );
        let bare = Facts { project: "P \"q\"".into(), ..Facts::default() };
        assert_eq!(
            body(&message(Event::Trigger(TriggerKind::Failed), &bare, PushLevel::Summary), AT),
            r#"{"schema":"kaava.push/1","event":"failed","at":1795700000000,"level":"summary","title":"Kaava","text":"P \"q\" · a tab failed","content":"P \"q\" · a tab failed","project":"P \"q\"","files":0}"#
        );
        assert_eq!(
            body(&message(Event::Test, &sample(), PushLevel::Detailed), AT),
            r#"{"schema":"kaava.push/1","event":"test","at":1795700000000,"level":"detailed","title":"Kaava","text":"Kaava · a test message: push works","content":"Kaava · a test message: push works"}"#
        );
        // Every body is JSON.
        for l in [PushLevel::Minimal, PushLevel::Summary, PushLevel::Detailed] {
            let v: serde_json::Value = serde_json::from_str(&body(&message(done, &sample(), l), AT)).unwrap();
            assert_eq!(v["schema"], SCHEMA);
        }
    }

    #[test]
    fn a_value_with_no_header_saved_goes_as_authorization() {
        let url = crate::notify::egress::check_url("https://hooks.example.com/x").unwrap();
        let m = message(Event::Test, &sample(), PushLevel::Minimal);
        let r = request(&url, &m, AT, None, Some(crate::environment::SecretValue::new("v".into())));
        assert_eq!(r.secret.as_ref().map(|(h, _)| h.as_str()), Some(DEFAULT_HEADER));
        assert!(request(&url, &m, AT, Some("X-Key"), None).secret.is_none(), "no value: no header");
        let r = request(&url, &m, AT, Some("X-Key"), Some(crate::environment::SecretValue::new("v".into())));
        assert_eq!(r.secret.as_ref().map(|(h, _)| h.as_str()), Some("X-Key"));
    }

    #[test]
    fn the_secret_header_is_a_plain_name() {
        assert!(check_header("Authorization").is_ok() && check_header("X-Kaava-Secret").is_ok());
        assert!(check_header("").is_err() && check_header("a b").is_err() && check_header("a:b").is_err() && check_header(&"a".repeat(65)).is_err());
        assert!(check_header(&"a".repeat(64)).is_ok());
        assert!(check_header("Host").is_err() && check_header("content-length").is_err());
    }
}
