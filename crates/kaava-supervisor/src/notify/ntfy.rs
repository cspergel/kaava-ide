//! ntfy (B4; [ntfy's publishing docs](https://docs.ntfy.sh/publish/), "Publish as JSON"): one POST
//! of a JSON body to the server's root URL, `{ "topic", "title", "message" }`, with
//! `Authorization: Bearer <token>` when an access token is set (key store). The server is the
//! user's choice: `https://ntfy.sh` or their own. The topic is made at random here, as ntfy.sh
//! advises (anyone who knows a topic can read it), and shown so the phone can subscribe.

use kaava_ipc::TriggerKind;

use super::{
    egress::{Request, Url},
    levels::{Event, Message},
};

/// The default server (the user can change it to their own).
pub const DEFAULT_SERVER: &str = "https://ntfy.sh";

/// A new random topic: `kaava-` and 32 hex digits (UUID v4's 122 random bits, from Windows'
/// generator): ntfy's topic rule is `[-_A-Za-z0-9]{1,64}`.
pub fn new_topic() -> String {
    format!("kaava-{}", uuid::Uuid::new_v4().simple())
}

/// A topic this supervisor would have made (one that came back from the database).
pub fn is_topic(t: &str) -> bool {
    t.len() <= 64 && !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The body for `m` to `topic`: the bytes the preview shows. Its keys in a fixed order (written
/// here, not by a map, so no build's features can reorder them).
pub fn body(topic: &str, m: &Message) -> String {
    let s = |v: &str| serde_json::Value::from(v).to_string();
    let mut out = format!(r#"{{"topic":{},"title":{},"message":{}"#, s(topic), s(m.title), s(&m.text));
    // A Needs you or a failure stands out on the phone; Done and the test are ntfy's default.
    if matches!(m.event, Event::Trigger(k) if k != TriggerKind::Done) {
        out.push_str(r#","priority":4"#);
    }
    out.push('}');
    out
}

/// The request: to the server's URL (a self-hosted ntfy under a path keeps its path).
pub fn request(server: &Url, topic: &str, m: &Message, token: Option<crate::environment::SecretValue>) -> Request {
    let secret = token.map(|t| ("authorization".to_owned(), crate::environment::SecretValue::new(format!("Bearer {}", t.as_str()))));
    Request { url: server.clone(), content_type: "application/json", headers: Vec::new(), secret, body: body(topic, m).into_bytes() }
}

#[cfg(test)]
mod tests {
    use kaava_ipc::PushLevel;

    use super::*;
    use crate::notify::levels::{message, sample};

    #[test]
    fn topics_are_random_and_valid() {
        let (a, b) = (new_topic(), new_topic());
        assert_ne!(a, b);
        assert!(is_topic(&a) && a.len() == 38 && a.starts_with("kaava-"), "{a}");
        assert!(!is_topic("") && !is_topic("a/b") && !is_topic(&"x".repeat(65)) && is_topic(&"x".repeat(64)));
    }

    /// N2's golden bodies, one per level.
    #[test]
    fn golden_bodies() {
        let done = Event::Trigger(TriggerKind::Done);
        let b = |e, l| body("kaava-t", &message(e, &sample(), l));
        assert_eq!(b(done, PushLevel::Minimal), r#"{"topic":"kaava-t","title":"Kaava","message":"App · S02 Done"}"#);
        assert_eq!(b(done, PushLevel::Summary), r#"{"topic":"kaava-t","title":"Kaava","message":"App · S02 Done · 3 files · Tests 12 passed"}"#);
        assert_eq!(b(done, PushLevel::Detailed), r#"{"topic":"kaava-t","title":"Kaava","message":"App · S02 Done · 3 files · Tests 12 passed · main.rs, lib.rs, README.md"}"#);
        assert_eq!(b(Event::Trigger(TriggerKind::NeedsYou), PushLevel::Minimal), r#"{"topic":"kaava-t","title":"Kaava","message":"App · S02 needs you","priority":4}"#);
        assert_eq!(b(Event::Test, PushLevel::Detailed), r#"{"topic":"kaava-t","title":"Kaava","message":"Kaava · a test message: push works"}"#);
    }
}
