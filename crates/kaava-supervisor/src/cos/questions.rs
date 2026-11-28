//! The questions panel's reader (the Chief of Staff plan, §2.2): the newest `kaava-questions` block
//! the lead wrote in its session at or after a time, read-only from its transcript through the
//! same reader as Describe's `kaava-team` (`SessionManager::block_reply`). Types nothing (R2).

use kaava_ipc::{ServerMsg, SessionId, cos::QUESTIONS_FENCE};

use crate::session::SessionManager;

/// The block's text and time as read (none yet), checked whole into the reply.
pub fn reply_of(id: SessionId, read: Option<(String, u64)>) -> ServerMsg {
    let none = ServerMsg::QuestionsReply { session_id: id, text: None, at: None, block: None, line: None, column: None, message: None };
    let Some((text, at)) = read else { return none };
    match super::blocks::questions(&text) {
        Ok(b) => ServerMsg::QuestionsReply { session_id: id, text: Some(text), at: Some(at), block: Some(Box::new(b)), line: None, column: None, message: None },
        Err((line, column, message)) => ServerMsg::QuestionsReply { session_id: id, text: Some(text), at: Some(at), block: None, line, column, message: Some(message) },
    }
}

/// [`kaava_ipc::ClientMsg::QuestionsReply`]: session `id`'s newest block from `after` on. A block
/// that says `"done": true` is the playbook runner's `questions_done:<id>` fact (the block's time).
pub fn reply(m: &SessionManager, id: SessionId, after: u64) -> ServerMsg {
    match m.block_reply(id, after, QUESTIONS_FENCE) {
        Ok(read) => {
            let msg = reply_of(id, read);
            if let Some(at) = done_at(&msg) {
                m.runs().questions_done(id, at);
            }
            msg
        }
        Err(e) => ServerMsg::Error { message: format!("questions_reply: {e:#}") },
    }
}

/// The time of a reply's block when it parsed and says `"done": true`.
pub fn done_at(msg: &ServerMsg) -> Option<u64> {
    match msg {
        ServerMsg::QuestionsReply { block: Some(b), at: Some(at), .. } if b.done => Some(*at),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_the_round_and_a_bad_one_is_named() {
        let ServerMsg::QuestionsReply { block, message, .. } = reply_of(1, Some((r#"{"round": 1, "questions": [{"n": 1, "q": "Disk?", "recommended": "Yes"}]}"#.into(), 5))) else { panic!() };
        assert_eq!((block.unwrap().questions.len(), message), (1, None));
        let ServerMsg::QuestionsReply { block, message, text, .. } = reply_of(1, Some(("{ nope".into(), 5))) else { panic!() };
        assert!(block.is_none() && message.is_some() && text.is_some());
        assert_eq!(reply_of(1, None), ServerMsg::QuestionsReply { session_id: 1, text: None, at: None, block: None, line: None, column: None, message: None });
    }

    /// Only a parsed block that says done is the runner's fact; a round, or a bad block, is not.
    #[test]
    fn only_a_done_block_is_the_fact() {
        assert_eq!(done_at(&reply_of(1, Some((r#"{"round": 3, "done": true, "summary": "ok"}"#.into(), 9)))), Some(9));
        assert_eq!(done_at(&reply_of(1, Some((r#"{"round": 3, "questions": [{"n": 1, "q": "x", "recommended": "y"}]}"#.into(), 9)))), None);
        assert_eq!(done_at(&reply_of(1, Some((r#"{"done": tru"#.into(), 9)))), None);
        assert_eq!(done_at(&reply_of(1, None)), None);
    }
}
