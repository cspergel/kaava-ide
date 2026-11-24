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

/// A marker's line is `key - offset[buffer]`: a trim, the commonest event (every line feed of a
/// full buffer), moves every marker of the buffer at once by moving the offset. A marker whose
/// line went below 0 is gone (xterm.js disposes it then); such markers are dropped lazily.
#[derive(Clone, Copy, Debug)]
struct Marker {
    buffer: Buffer,
    key: i64,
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

/// Trimmed lines between two sweeps of the markers that went below line 0.
const PURGE_EVERY: i64 = 512;

#[derive(Debug, Default)]
pub struct Links {
    /// `_nextId - 1`.
    last_id: u32,
    entries: HashMap<u32, Entry>,
    with_id: HashMap<(String, String), u32>,
    /// Per buffer (`Buffer as usize`): the trims so far; the greatest marker key; the trims since
    /// the last sweep.
    offset: [i64; 3],
    max_key: [i64; 3],
    unswept: [i64; 3],
}

impl Links {
    fn line(&self, m: &Marker) -> i64 {
        m.key - self.offset[m.buffer as usize]
    }

    fn live(&self, m: &Marker) -> bool {
        self.line(m) >= 0
    }

    fn marker(&mut self, buffer: Buffer, line: i64) -> Marker {
        let key = line + self.offset[buffer as usize];
        self.max_key[buffer as usize] = self.max_key[buffer as usize].max(key);
        Marker { buffer, key }
    }

    /// `registerLink`: the `urlId` of a link opened at line `line` of `buffer`.
    pub fn register(&mut self, id: Option<&str>, uri: &str, buffer: Buffer, line: i64) -> u32 {
        if let Some(id) = id {
            let key = (id.to_owned(), uri.to_owned());
            if let Some(&url_id) = self.with_id.get(&key) {
                if self.alive(url_id) {
                    self.add_line(url_id, buffer, line);
                    return url_id;
                }
                // Its last marker was trimmed (and not swept yet): xterm.js removed it then.
                self.entries.remove(&url_id);
            }
            let url_id = self.new_entry(Some(key.clone()), buffer, line);
            self.with_id.insert(key, url_id);
            return url_id;
        }
        self.new_entry(None, buffer, line)
    }

    fn new_entry(&mut self, key: Option<(String, String)>, buffer: Buffer, line: i64) -> u32 {
        self.last_id += 1;
        let marker = self.marker(buffer, line);
        self.entries.insert(self.last_id, Entry { key, markers: vec![marker] });
        self.last_id
    }

    /// `addLineToLink`: a marker for `line` unless the link has one with that line number (in any
    /// buffer: xterm.js compares the numbers only). Nothing for a link whose data went.
    #[inline]
    pub fn add_line(&mut self, url_id: u32, buffer: Buffer, line: i64) {
        let Some(entry) = self.entries.get(&url_id) else { return };
        // Most prints are on the line added last.
        if entry.markers.last().is_some_and(|m| self.live(m) && self.line(m) == line) {
            return;
        }
        if !entry.markers.iter().any(|m| self.live(m)) || entry.markers.iter().any(|m| self.live(m) && self.line(m) == line) {
            return;
        }
        let marker = self.marker(buffer, line);
        self.entries.get_mut(&url_id).unwrap().markers.push(marker);
    }

    /// `getLinkData(urlId) !== undefined`.
    pub fn alive(&self, url_id: u32) -> bool {
        self.entries.get(&url_id).is_some_and(|e| e.markers.iter().any(|m| self.live(m)))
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
        let b = buffer as usize;
        let max_line = self.max_key[b].saturating_sub(self.offset[b]);
        match event {
            Event::Trim(n) => {
                self.offset[b] += n;
                self.unswept[b] += n;
                if self.unswept[b] >= PURGE_EVERY {
                    self.unswept[b] = 0;
                    self.sweep(|_| true);
                }
                return;
            },
            // No marker at or past the index: nothing moves or goes.
            Event::Insert { index, .. } | Event::Delete { index, .. } | Event::Clear(index) if index > max_line => return,
            _ => {},
        }
        let offset = self.offset;
        let mut max_key = i64::MIN;
        self.sweep(|m| {
            if m.buffer != buffer {
                return true;
            }
            let line = m.key - offset[b];
            let keep = match event {
                Event::Insert { index, amount } => {
                    if line >= index {
                        m.key += amount;
                    }
                    true
                },
                Event::Delete { index, amount } => {
                    if line >= index && line < index + amount {
                        false
                    } else {
                        if line > index {
                            m.key -= amount;
                        }
                        true
                    }
                },
                Event::Clear(y) => line != y,
                Event::ClearAll => false,
                Event::Trim(_) => unreachable!(),
            };
            if keep {
                max_key = max_key.max(m.key);
            }
            keep
        });
        self.max_key[b] = max_key;
    }

    /// Keeps the live markers `f` keeps (it may move them); a link left with none goes.
    fn sweep(&mut self, mut f: impl FnMut(&mut Marker) -> bool) {
        let offset = self.offset;
        let with_id = &mut self.with_id;
        self.entries.retain(|_, entry| {
            entry.markers.retain_mut(|m| m.key - offset[m.buffer as usize] >= 0 && f(m));
            let alive = !entry.markers.is_empty();
            if let (false, Some(key)) = (alive, &entry.key) {
                with_id.remove(key);
            }
            alive
        });
    }

    /// A reset makes new buffers: the old ones' markers stay as they are, for good.
    pub fn orphan(&mut self) {
        let offset = self.offset;
        self.sweep(|_| true);
        for entry in self.entries.values_mut() {
            for m in &mut entry.markers {
                m.key -= offset[m.buffer as usize];
                m.buffer = Buffer::Gone;
            }
        }
        self.offset = [0; 3];
        self.max_key = [i64::MIN; 3];
        self.unswept = [0; 3];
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
    fn trims_move_every_marker_at_once_and_sweeps_drop_what_went() {
        let mut l = Links::default();
        let a = l.register(Some("x"), "http://a", Buffer::Main, 10);
        let b = l.register(None, "http://b", Buffer::Main, 2_000);
        for _ in 0..10 {
            l.event(Buffer::Main, Event::Trim(1));
        }
        assert!(l.alive(a), "line 0");
        l.event(Buffer::Main, Event::Trim(1));
        assert!(!l.alive(a), "trimmed");
        assert_ne!(l.register(Some("x"), "http://a", Buffer::Main, 0), a, "a new link once it went");
        l.add_line(b, Buffer::Main, 1_989);
        l.event(Buffer::Main, Event::Clear(1_989));
        assert!(!l.alive(b), "its one marker was on that line, 11 trims later");
        // Sweeps run every so many trimmed lines, and keep what lives.
        let c = l.register(None, "http://c", Buffer::Main, 5_000);
        for _ in 0..PURGE_EVERY * 3 {
            l.event(Buffer::Main, Event::Trim(1));
        }
        assert!(l.alive(c));
        assert_eq!(l.entries.len(), 1, "the dead ones were swept: only c is left");
    }

    #[test]
    fn events_past_the_newest_marker_move_nothing() {
        let mut l = Links::default();
        let a = l.register(None, "http://a", Buffer::Main, 3);
        l.event(Buffer::Main, Event::Delete { index: 4, amount: 1 });
        l.event(Buffer::Main, Event::Clear(4));
        assert!(l.alive(a));
        l.event(Buffer::Main, Event::Insert { index: 3, amount: 2 });
        l.event(Buffer::Main, Event::Clear(3));
        assert!(l.alive(a), "moved to 5");
        l.event(Buffer::Main, Event::Delete { index: 5, amount: 1 });
        assert!(!l.alive(a));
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
