//! Kaava P13: xterm.js 6.0.0's `OscLinkService` and the line markers it keeps a link's data alive
//! with (`src/common/services/OscLinkService.ts`, `Buffer.addMarker` / `clearMarkers` /
//! `clearAllMarkers` and the `CircularList` events in `src/common/buffer/`, tag `6.0.0`, MIT, (c)
//! the xterm.js authors).
//!
//! xterm.js gives every OSC 8 link a `urlId`, which the cells and the pen carry. Its data (the URI)
//! lives as long as one of the link's markers does: one on the line the link was opened on, and one
//! on every line a char was printed on while it was open. A marker is a line index into its
//! buffer's list, moved by the list's trim, insert and delete events, and disposed when its line is
//! trimmed, deleted, or reset by ED (`clearMarkers`), and with every marker of the alternate buffer
//! when it is left. Cells whose link has no data left keep the `urlId`: xterm.js shows them with
//! its link underline, as links nothing can open. `Term` sends the events where xterm.js's lists
//! fire them; this keeps the markers and answers whether a link is still alive.
use std::collections::HashMap;

/// Which list a marker indexes: the main buffer's, the alternate buffer's, or one a reset replaced
/// (its markers never move or go again: xterm.js's old list fires no more events).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Buffer {
    Main,
    Alt,
    Gone,
}

#[derive(Clone, Copy, Debug)]
struct Marker {
    buffer: Buffer,
    line: i64,
}

#[derive(Debug)]
struct Entry {
    /// `(id, uri)` of a link opened with an id (`_entriesWithId`).
    key: Option<(String, String)>,
    markers: Vec<Marker>,
}

/// A `CircularList` event on one buffer's lines.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    /// `onTrim`: the oldest `n` lines went.
    Trim(i64),
    /// `onInsert`: `amount` lines inserted at `index`.
    Insert { index: i64, amount: i64 },
    /// `onDelete`: `amount` lines deleted at `index`.
    Delete { index: i64, amount: i64 },
    /// `Buffer.clearMarkers(y)`.
    Clear(i64),
    /// `Buffer.clearAllMarkers()`.
    ClearAll,
}

#[derive(Debug, Default)]
pub struct Links {
    /// `_nextId - 1`.
    last_id: u32,
    entries: HashMap<u32, Entry>,
    with_id: HashMap<(String, String), u32>,
}

impl Links {
    /// `registerLink`: the `urlId` of a link opened at line `line` of `buffer`.
    pub fn register(&mut self, id: Option<&str>, uri: &str, buffer: Buffer, line: i64) -> u32 {
        if let Some(id) = id {
            let key = (id.to_owned(), uri.to_owned());
            if let Some(&url_id) = self.with_id.get(&key) {
                self.add_line(url_id, buffer, line);
                return url_id;
            }
            let url_id = self.new_entry(Some(key.clone()), buffer, line);
            self.with_id.insert(key, url_id);
            return url_id;
        }
        self.new_entry(None, buffer, line)
    }

    fn new_entry(&mut self, key: Option<(String, String)>, buffer: Buffer, line: i64) -> u32 {
        self.last_id += 1;
        self.entries.insert(self.last_id, Entry { key, markers: vec![Marker { buffer, line }] });
        self.last_id
    }

    /// `addLineToLink`: a marker for `line` unless the link has one with that line number (in any
    /// buffer: xterm.js compares the numbers only). Nothing for a link whose data went.
    #[inline]
    pub fn add_line(&mut self, url_id: u32, buffer: Buffer, line: i64) {
        if let Some(entry) = self.entries.get_mut(&url_id) {
            if entry.markers.iter().all(|m| m.line != line) {
                entry.markers.push(Marker { buffer, line });
            }
        }
    }

    /// `getLinkData(urlId) !== undefined`.
    pub fn alive(&self, url_id: u32) -> bool {
        self.entries.contains_key(&url_id)
    }

    /// Whether any link has data (so events have markers to move).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// An event on `buffer`'s lines: its markers move or go; a link left with none goes.
    pub fn event(&mut self, buffer: Buffer, event: Event) {
        if self.entries.is_empty() {
            return;
        }
        let with_id = &mut self.with_id;
        self.entries.retain(|_, entry| {
            entry.markers.retain_mut(|m| {
                if m.buffer != buffer {
                    return true;
                }
                match event {
                    Event::Trim(n) => {
                        m.line -= n;
                        m.line >= 0
                    },
                    Event::Insert { index, amount } => {
                        if m.line >= index {
                            m.line += amount;
                        }
                        true
                    },
                    Event::Delete { index, amount } => {
                        if m.line >= index && m.line < index + amount {
                            return false;
                        }
                        if m.line > index {
                            m.line -= amount;
                        }
                        true
                    },
                    Event::Clear(y) => m.line != y,
                    Event::ClearAll => false,
                }
            });
            let alive = !entry.markers.is_empty();
            if let (false, Some(key)) = (alive, &entry.key) {
                with_id.remove(key);
            }
            alive
        });
    }

    /// A reset makes new buffers: the old ones' markers stay as they are, for good.
    pub fn orphan(&mut self) {
        for entry in self.entries.values_mut() {
            for m in &mut entry.markers {
                m.buffer = Buffer::Gone;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_lives_while_one_of_its_markers_does() {
        let mut l = Links::default();
        let a = l.register(None, "http://a", Buffer::Main, 3);
        l.add_line(a, Buffer::Main, 4);
        l.event(Buffer::Main, Event::Clear(3));
        assert!(l.alive(a));
        l.event(Buffer::Alt, Event::Clear(4));
        assert!(l.alive(a), "another buffer's event");
        l.event(Buffer::Main, Event::Delete { index: 4, amount: 1 });
        assert!(!l.alive(a));
        l.add_line(a, Buffer::Main, 5);
        assert!(!l.alive(a), "a link whose data went stays gone");
    }

    #[test]
    fn markers_move_with_events_and_ids_share_an_entry() {
        let mut l = Links::default();
        let a = l.register(Some("x"), "http://a", Buffer::Main, 2);
        assert_eq!(l.register(Some("x"), "http://a", Buffer::Main, 2), a);
        assert_ne!(l.register(Some("x"), "http://b", Buffer::Main, 2), a);
        assert_ne!(l.register(None, "http://a", Buffer::Main, 2), l.register(None, "http://a", Buffer::Main, 2));
        l.event(Buffer::Main, Event::Insert { index: 2, amount: 1 });
        l.event(Buffer::Main, Event::Clear(2));
        assert!(l.alive(a), "moved to 3");
        l.event(Buffer::Main, Event::Trim(4));
        assert!(!l.alive(a), "trimmed");
        // Once its data went, the same id and URI make a new link.
        assert_ne!(l.register(Some("x"), "http://a", Buffer::Main, 0), a);
    }
}
