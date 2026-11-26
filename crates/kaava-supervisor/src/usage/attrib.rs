//! Who used it (the quota forecaster plan, QF2): each counted message goes to an open Kaava tab,
//! an ended one, another terminal, or the background.
//!
//! - **A Kaava tab:** its conversation is (or was, this run or an earlier one) linked to a tab.
//!   Subagents' records carry their parent's `sessionId`, so they are the tab's too.
//! - **Background:** an Agent SDK session (`entrypoint` `sdk-*`, or none: a plugin's bundled
//!   2.0.77), counted apart, as the user asked (QF2).
//! - **Another terminal:** a Claude Code CLI session no Kaava tab ever linked.
//!
//! A conversation linked later (a tab's first records can be read before its link) is the tab's
//! from then on, its earlier records included: attribution is applied when the model runs, never
//! stored with the counts.

use std::collections::{HashMap, HashSet};

use kaava_ipc::SessionId;

use super::{model::Attribution, record::Entry};

/// The model's name for an ended Kaava tab's conversation (its usage is "other activity").
pub const ENDED: &str = "ended:";

/// The links attribution needs.
#[derive(Debug, Default)]
pub struct Links {
    /// Conversations linked to a tab open now.
    pub open: HashMap<String, SessionId>,
    /// Conversations that were a Kaava tab's (stored, so a restart keeps them).
    pub kaava: HashSet<String>,
}

impl Links {
    /// A message of `conversation`, started from `entry`: who, and the model's session name for it
    /// (an open tab's id; `ended:<conversation>` for a tab no longer open; the conversation
    /// otherwise).
    pub fn of(&self, conversation: &str, entry: Entry) -> (Attribution, String) {
        if let Some(tab) = self.open.get(conversation) {
            (Attribution::KaavaTab, tab.to_string())
        } else if self.kaava.contains(conversation) {
            (Attribution::KaavaTab, format!("{ENDED}{conversation}"))
        } else if entry == Entry::Sdk {
            (Attribution::Background, conversation.to_owned())
        } else {
            (Attribution::OtherTerminal, conversation.to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linked_conversation_is_its_tabs_an_sdk_one_background_and_the_rest_another_terminal() {
        let mut l = Links::default();
        l.open.insert("c1".into(), 3);
        l.kaava.insert("c1".into());
        l.kaava.insert("c0".into());
        assert_eq!(l.of("c1", Entry::Cli), (Attribution::KaavaTab, "3".into()));
        assert_eq!(l.of("c1", Entry::Sdk), (Attribution::KaavaTab, "3".into()), "a tab's own records, whatever their entry");
        assert_eq!(l.of("c0", Entry::Cli), (Attribution::KaavaTab, "ended:c0".into()), "a tab no longer open");
        assert_eq!(l.of("c2", Entry::Sdk), (Attribution::Background, "c2".into()));
        assert_eq!(l.of("c3", Entry::Cli), (Attribution::OtherTerminal, "c3".into()));
    }
}
