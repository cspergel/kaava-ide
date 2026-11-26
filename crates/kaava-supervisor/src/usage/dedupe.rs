//! Counting each API message once (the quota forecaster plan, §2.4; Task 1's shapes): Claude Code
//! writes one message as 1 to 9+ records, each with the same `message.id` and `requestId` and the
//! same usage, except that `output_tokens` may grow record by record (the last is the largest). A
//! message is keyed by both ids, and counted once, with its largest output: a later record with a
//! larger count adds only the difference.
//!
//! - **Scope: a conversation and its fork family.** A conversation's main file and its subagents'
//!   files share its `sessionId`, so they share one set. A fork (`--fork-session`) starts with
//!   copies of its parent's records, the same ids under a new `sessionId`: it joins its parent's
//!   family, so the copies count nothing. Two conversations that are not related never share a
//!   set: an id is never matched across them.
//! - **Bounded:** each family keeps its last [`RECENT`] messages (a message's records come
//!   together, so an older one is never seen again in practice).

use std::collections::{HashMap, VecDeque};

/// How many messages a family remembers.
pub const RECENT: usize = 4096;

/// A message's key: `message.id` and `requestId` (absent on a few old and `<synthetic>` records).
pub type Key = (String, Option<String>);

#[derive(Debug, Default)]
struct Recent {
    order: VecDeque<Key>,
    output: HashMap<Key, u64>,
}

/// What a record adds (see [`Dedupe::see`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// A message not seen before: count it whole.
    New,
    /// More of a message counted already: its output grew by this much.
    More(u64),
    /// Nothing new.
    Known,
}

#[derive(Debug, Default)]
pub struct Dedupe {
    /// A conversation's family (its fork root), when it is a fork.
    family: HashMap<String, String>,
    sets: HashMap<String, Recent>,
}

impl Dedupe {
    pub fn new() -> Self {
        Self::default()
    }

    fn root<'a>(&'a self, session: &'a str) -> &'a str {
        let mut s = session;
        // A fork of a fork: up to its root (bounded: a cycle stops it).
        for _ in 0..16 {
            match self.family.get(s) {
                Some(p) if p != s => s = p,
                _ => break,
            }
        }
        s
    }

    /// `session` is a fork of `parent`: one family from now on (what either counted stays).
    pub fn fork(&mut self, session: &str, parent: &str) {
        let (child, root) = (self.root(session).to_owned(), self.root(parent).to_owned());
        if child == root {
            return;
        }
        if let Some(mine) = self.sets.remove(&child) {
            let theirs = self.sets.entry(root.clone()).or_default();
            for k in mine.order {
                let Some(&o) = mine.output.get(&k) else { continue };
                match theirs.output.get_mut(&k) {
                    Some(at) => *at = (*at).max(o),
                    None => {
                        theirs.output.insert(k.clone(), o);
                        theirs.order.push_back(k);
                    }
                }
            }
            while theirs.order.len() > RECENT {
                if let Some(old) = theirs.order.pop_front() {
                    theirs.output.remove(&old);
                }
            }
        }
        self.family.insert(child, root);
    }

    /// A record of message `key` in conversation `session`, with `output` tokens.
    pub fn see(&mut self, session: &str, key: &Key, output: u64) -> Seen {
        let root = self.root(session).to_owned();
        let set = self.sets.entry(root).or_default();
        match set.output.get_mut(key) {
            Some(o) if output > *o => {
                let more = output - *o;
                *o = output;
                Seen::More(more)
            }
            Some(_) => Seen::Known,
            None => {
                set.output.insert(key.clone(), output);
                set.order.push_back(key.clone());
                if set.order.len() > RECENT
                    && let Some(old) = set.order.pop_front()
                {
                    set.output.remove(&old);
                }
                Seen::New
            }
        }
    }

    /// What `session`'s family remembers of message `key`: its output counted so far.
    pub fn counted(&self, session: &str, key: &Key) -> Option<u64> {
        self.sets.get(self.root(session))?.output.get(key).copied()
    }

    /// Messages remembered, in all (tests; memory).
    pub fn len(&self) -> usize {
        self.sets.values().map(|s| s.order.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(m: &str, r: Option<&str>) -> Key {
        (m.into(), r.map(Into::into))
    }

    #[test]
    fn a_message_counts_once_and_a_larger_output_adds_the_difference() {
        let mut d = Dedupe::new();
        let a = k("msg_a", Some("req_a"));
        assert_eq!(d.see("s", &a, 35), Seen::New);
        assert_eq!(d.see("s", &a, 35), Seen::Known);
        assert_eq!(d.see("s", &a, 1290), Seen::More(1255));
        assert_eq!(d.see("s", &a, 40), Seen::Known, "a smaller count later adds nothing");
        assert_eq!(d.counted("s", &a), Some(1290));
    }

    #[test]
    fn the_same_ids_in_two_unrelated_conversations_count_twice_but_a_forks_copies_do_not() {
        let mut d = Dedupe::new();
        let a = k("msg_a", Some("req_a"));
        assert_eq!(d.see("parent", &a, 10), Seen::New);
        assert_eq!(d.see("stranger", &a, 10), Seen::New, "never matched across unrelated conversations");
        d.fork("child", "parent");
        assert_eq!(d.see("child", &a, 10), Seen::Known, "a fork's copy");
        // A fork read before its parent: the parent's own records then count nothing more.
        let b = k("msg_b", Some("req_b"));
        d.fork("late-child", "late-parent");
        assert_eq!(d.see("late-child", &b, 7), Seen::New);
        assert_eq!(d.see("late-parent", &b, 7), Seen::Known);
    }

    #[test]
    fn the_request_id_is_part_of_the_key() {
        let mut d = Dedupe::new();
        assert_eq!(d.see("s", &k("msg_a", Some("req_1")), 5), Seen::New);
        assert_eq!(d.see("s", &k("msg_a", Some("req_2")), 5), Seen::New);
        assert_eq!(d.see("s", &k("msg_a", None), 5), Seen::New);
    }

    #[test]
    fn a_family_remembers_its_last_4096_messages() {
        let mut d = Dedupe::new();
        for i in 0..=RECENT {
            assert_eq!(d.see("s", &k(&format!("m{i}"), None), 1), Seen::New);
        }
        assert_eq!(d.len(), RECENT);
        assert_eq!(d.see("s", &k(&format!("m{RECENT}"), None), 1), Seen::Known, "the newest kept");
        assert_eq!(d.counted("s", &k("m0", None)), None, "the oldest forgotten");
    }
}
