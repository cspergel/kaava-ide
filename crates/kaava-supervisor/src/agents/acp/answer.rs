//! Permission requests (`session/request_permission`): opened, answered once, withdrawn. **The only
//! code that sends a permission request's outcome** (the ACP plan, §2.4; gate AA4): no other file
//! builds one (`tests/acp_answer.rs` holds the source to it).
//!
//! - `selected` is sent only for a client's [`crate::agents::acp::session::Session::answer`]: the
//!   user's click on one of that request's own options, while it is open, at most once, from a
//!   desktop (the phone's bridge is refused until its own setting allows it: the plan's Task X8).
//! - `cancelled` is sent only by [`Answers::cancel_all`]: the user's Stop, the user's close of the
//!   tab, or Kaava's own shutdown (the spec's one required answer after `session/cancel`).
//! - **No timer exists here.** A request stays open until it is answered, cancelled by the user, or
//!   the agent withdraws it (`$/cancel_request`, answered `-32800`) or goes away.

use std::collections::VecDeque;

use kaava_ipc::acp::{AcpAnswerRefusal, AcpEvent, AcpOption, AcpOutcome, AcpTool};
use serde_json::{Value, json};

use super::rpc::{Peer, REQUEST_CANCELLED};

/// Requests closed lately, remembered so a late answer to one is refused as stale.
const CLOSED_KEPT: usize = 256;

/// One open permission request.
#[derive(Debug, Clone)]
pub struct Open {
    /// The agent's JSON-RPC id, answered once.
    pub rpc_id: Value,
    /// Its id on Kaava's wire (the JSON-RPC id as text).
    pub request_id: String,
    pub tool: AcpTool,
    pub options: Vec<AcpOption>,
}

/// Who sent an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// A desktop's connection: the user's click.
    Desktop,
    /// The phone's bridge (refused until the plan's Task X8 and its setting).
    Phone,
}

/// Why every open request is cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelWhy {
    /// The user's Stop.
    Stop,
    /// The user closed the tab.
    Close,
    /// Kaava shuts down (the spec's "internal cancellation").
    Shutdown,
}

/// A session's permission requests.
#[derive(Debug, Default)]
pub struct Answers {
    open: Vec<Open>,
    closed: VecDeque<String>,
}

/// A wire id for an agent's JSON-RPC id.
pub fn request_id(rpc_id: &Value) -> String {
    match rpc_id {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

impl Answers {
    /// Whether any request is open (the tab says Needs you).
    pub fn any_open(&self) -> bool {
        !self.open.is_empty()
    }

    pub fn open_ids(&self) -> Vec<String> {
        self.open.iter().map(|o| o.request_id.clone()).collect()
    }

    /// The agent asked: kept open until a user's act or the agent's withdrawal. `None` (and the
    /// agent told `-32600`) for an id already open.
    pub fn ask<P>(&mut self, peer: &Peer<P>, rpc_id: Value, tool: AcpTool, options: Vec<AcpOption>) -> Option<AcpEvent> {
        let request_id = request_id(&rpc_id);
        if self.open.iter().any(|o| o.request_id == request_id) {
            peer.respond_error(&rpc_id, -32600, "a request with this id is already open");
            return None;
        }
        self.closed.retain(|c| *c != request_id);
        let ev = AcpEvent::Permission { request_id: request_id.clone(), tool: tool.clone(), options: options.clone() };
        self.open.push(Open { rpc_id, request_id, tool, options });
        Some(ev)
    }

    fn close(&mut self, i: usize) -> Open {
        let o = self.open.remove(i);
        self.closed.push_back(o.request_id.clone());
        if self.closed.len() > CLOSED_KEPT {
            self.closed.pop_front();
        }
        o
    }

    /// The user's answer: option `option_id` of open request `request_id`, sent as `selected`, once.
    pub fn answer<P>(&mut self, peer: &Peer<P>, request_id: &str, option_id: &str, who: Who) -> Result<AcpEvent, AcpAnswerRefusal> {
        if who != Who::Desktop {
            return Err(AcpAnswerRefusal::NotAllowed);
        }
        let Some(i) = self.open.iter().position(|o| o.request_id == request_id) else { return Err(AcpAnswerRefusal::Stale) };
        if !self.open[i].options.iter().any(|o| o.option_id == option_id) {
            return Err(AcpAnswerRefusal::UnknownOption);
        }
        let o = self.close(i);
        peer.respond(&o.rpc_id, json!({ "outcome": { "outcome": "selected", "optionId": option_id } }));
        Ok(AcpEvent::PermissionClosed { request_id: o.request_id, outcome: AcpOutcome::Selected, option_id: Some(option_id.to_owned()) })
    }

    /// Every open request answered `cancelled` (the user's Stop or close, or Kaava's shutdown), and
    /// nothing else.
    pub fn cancel_all<P>(&mut self, peer: &Peer<P>, _why: CancelWhy) -> Vec<AcpEvent> {
        let mut out = Vec::new();
        while !self.open.is_empty() {
            let o = self.close(0);
            peer.respond(&o.rpc_id, json!({ "outcome": { "outcome": "cancelled" } }));
            out.push(AcpEvent::PermissionClosed { request_id: o.request_id, outcome: AcpOutcome::Cancelled, option_id: None });
        }
        out
    }

    /// The agent withdrew request `rpc_id` (`$/cancel_request`): answered `-32800` if still open.
    pub fn withdraw<P>(&mut self, peer: &Peer<P>, rpc_id: &Value) -> Option<AcpEvent> {
        let id = request_id(rpc_id);
        let i = self.open.iter().position(|o| o.request_id == id)?;
        let o = self.close(i);
        peer.respond_error(&o.rpc_id, REQUEST_CANCELLED, "request cancelled");
        Some(AcpEvent::PermissionClosed { request_id: o.request_id, outcome: AcpOutcome::Withdrawn, option_id: None })
    }

    /// The agent is gone: every open request is forgotten (nothing is sent).
    pub fn gone(&mut self) -> Vec<AcpEvent> {
        let mut out = Vec::new();
        while !self.open.is_empty() {
            let o = self.close(0);
            out.push(AcpEvent::PermissionClosed { request_id: o.request_id, outcome: AcpOutcome::Withdrawn, option_id: None });
        }
        out
    }

    /// The open request's tool, by its wire id.
    pub fn get(&self, request_id: &str) -> Option<&Open> {
        self.open.iter().find(|o| o.request_id == request_id)
    }
}

/// A permission request's options as the agent sent them (`optionId`, `name`, `kind`), in the
/// agent's order; a malformed one left out.
pub fn options(params: &Value) -> Vec<AcpOption> {
    params
        .get("options")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .take(16)
                .filter_map(|o| {
                    Some(AcpOption {
                        option_id: o.get("optionId")?.as_str()?.to_owned(),
                        name: super::events::cap(o.get("name").and_then(Value::as_str).unwrap_or(""), 512),
                        kind: o.get("kind").and_then(|k| serde_json::from_value(k.clone()).ok()).unwrap_or(kaava_ipc::acp::AcpOptionKind::Unknown),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use kaava_ipc::acp::AcpOptionKind;

    use super::*;

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Buf {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        }
    }

    fn tool() -> AcpTool {
        serde_json::from_value(json!({"tool_call_id": "c1"})).unwrap()
    }

    fn opts() -> Vec<AcpOption> {
        vec![AcpOption { option_id: "allow".into(), name: "Allow once".into(), kind: AcpOptionKind::AllowOnce }, AcpOption { option_id: "no".into(), name: "Reject".into(), kind: AcpOptionKind::RejectOnce }]
    }

    #[test]
    fn an_answer_is_sent_once_only_for_one_of_the_requests_own_options() {
        let b = Buf::default();
        let peer: Peer<()> = Peer::new(Box::new(b.clone()));
        let mut a = Answers::default();
        assert!(a.ask(&peer, json!(4), tool(), opts()).is_some());
        assert!(a.ask(&peer, json!(4), tool(), opts()).is_none(), "an id already open");
        assert_eq!(a.answer(&peer, "4", "allow", Who::Phone), Err(AcpAnswerRefusal::NotAllowed));
        assert_eq!(a.answer(&peer, "4", "always", Who::Desktop), Err(AcpAnswerRefusal::UnknownOption));
        assert_eq!(a.answer(&peer, "5", "allow", Who::Desktop), Err(AcpAnswerRefusal::Stale));
        assert!(a.answer(&peer, "4", "allow", Who::Desktop).is_ok());
        assert_eq!(a.answer(&peer, "4", "no", Who::Desktop), Err(AcpAnswerRefusal::Stale), "a second click");
        let sent = b.lines();
        assert_eq!(sent.len(), 2, "the duplicate's error and the one answer: {sent:?}");
        assert_eq!(sent[1], json!({"jsonrpc": "2.0", "id": 4, "result": {"outcome": {"outcome": "selected", "optionId": "allow"}}}));
    }

    #[test]
    fn stop_answers_every_open_request_cancelled_and_a_withdrawn_one_is_stale() {
        let b = Buf::default();
        let peer: Peer<()> = Peer::new(Box::new(b.clone()));
        let mut a = Answers::default();
        a.ask(&peer, json!(1), tool(), opts());
        a.ask(&peer, json!("x"), tool(), opts());
        a.ask(&peer, json!(3), tool(), opts());
        assert!(a.withdraw(&peer, &json!(3)).is_some());
        assert!(a.withdraw(&peer, &json!(3)).is_none());
        assert_eq!(a.answer(&peer, "3", "allow", Who::Desktop), Err(AcpAnswerRefusal::Stale));
        assert_eq!(a.cancel_all(&peer, CancelWhy::Stop).len(), 2);
        assert!(!a.any_open());
        let sent = b.lines();
        assert_eq!(sent[0]["error"]["code"], -32800);
        assert_eq!(sent[1], json!({"jsonrpc": "2.0", "id": 1, "result": {"outcome": {"outcome": "cancelled"}}}));
        assert_eq!(sent[2]["id"], "x");
        assert_eq!(sent.len(), 3);
        a.ask(&peer, json!(9), tool(), opts());
        assert_eq!(a.gone().len(), 1);
        assert_eq!(b.lines().len(), 3, "the agent gone: nothing sent");
    }
}
