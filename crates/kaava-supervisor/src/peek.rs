//! Peek (the Spy plan, Task 6): a live picture of a session's screen for a client, from the
//! headless engine, as rows of style runs ([`kaava_ipc::PeekScreen`], the plan's D5). It starts no
//! process and adds no PTY.
//!
//! - **The picture** is the timeline's frame ([`crate::timeline::frame`]): under the session lock
//!   only the visible grid's cells are copied ([`Grid::copy`]); the runs are built off it
//!   ([`Frame::build`]) and made the wire's shape by [`screen`]. A stored timeline frame, once
//!   opened, is sent the same way ([`screen`]), so the desktop draws both with one renderer.
//! - **When** ([`Book`], pure: the caller gives the clock): one frame at the start, then one
//!   whenever the session's output moved since the last, at most `fps` a second. A deadline is
//!   armed only by output ([`Book::output`]), so a quiet session, or no peek at all, arms nothing.
//! - **Where:** each peek has its connection's [`Sink`]; at most [`MAX_PEEKS`] per connection.
//!
//! The thread that waits for the deadlines and the session lock are `session.rs`'s
//! (`PeekTimers`), as for the other timers.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use kaava_ipc::{MAX_PEEK_FPS, MAX_PEEKS, PeekColour, PeekRun, PeekScreen, PeekStyle, ServerMsg, SessionId};

use crate::timeline::frame::{Colour, Frame, Grid};

/// A frame as Peek sends it: its styles in a table, in the order first used.
pub fn screen(f: &Frame) -> PeekScreen {
    let (styles, lines) = styled(f.lines.iter());
    PeekScreen { cols: f.cols, rows: f.rows, alt: f.alt, cursor: f.cursor.map(|(x, y)| [x, y]), styles, lines }
}

/// Rows as the wire has them, and the styles their runs name, in the order first used.
pub fn styled<'a>(lines: impl Iterator<Item = &'a Vec<crate::timeline::frame::Run>>) -> (Vec<PeekStyle>, Vec<Vec<PeekRun>>) {
    let colour = |c: Colour| match c {
        Colour::Default => PeekColour::Default,
        Colour::Index(i) => PeekColour::Index(i),
        Colour::Rgb(r, g, b) => PeekColour::Rgb(r, g, b),
    };
    let mut styles: Vec<PeekStyle> = Vec::new();
    let mut index = HashMap::new();
    let lines = lines
        .map(|runs| {
            runs.iter()
                .map(|r| {
                    let at = *index.entry(r.style).or_insert_with(|| {
                        styles.push(PeekStyle(colour(r.style.fg), colour(r.style.bg), r.style.attrs));
                        styles.len() as u32 - 1
                    });
                    PeekRun(r.col, r.cells, at, r.text.clone())
                })
                .collect()
        })
        .collect();
    (styles, lines)
}

/// Where a connection's peeks go: its key (one per connection) and how a message is sent there.
#[derive(Clone)]
pub struct Sink {
    pub conn: usize,
    send: Arc<dyn Fn(ServerMsg) -> bool + Send + Sync>,
}

impl Sink {
    pub fn new(conn: usize, send: impl Fn(ServerMsg) -> bool + Send + Sync + 'static) -> Self {
        Self { conn, send: Arc::new(send) }
    }

    /// Sends `m` as it is.
    pub fn send_msg(&self, m: ServerMsg) -> bool {
        (self.send)(m)
    }

    /// Sends session `id`'s picture of `grid`: built here, off the session lock.
    pub fn send(&self, id: SessionId, grid: &Grid) -> bool {
        (self.send)(ServerMsg::Peek { session_id: id, screen: Box::new(screen(&Frame::build(grid))) })
    }
}

/// Why a peek was not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// `fps` is not 1 to [`MAX_PEEK_FPS`].
    Fps,
    /// The connection already holds [`MAX_PEEKS`] others.
    Full,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Fps => write!(f, "peek: fps is 1 to {MAX_PEEK_FPS}"),
            Refused::Full => write!(f, "peek: at most {MAX_PEEKS} peeks per connection"),
        }
    }
}

/// Gate A8's figure (the Spy plan: "the frame built under the session lock in ≤ 0.5 ms"): how long
/// each frame held the session lock (the engine settled and its grid copied), the last
/// [`LockTimes::KEPT`] of them. Pure.
#[derive(Debug, Default)]
pub struct LockTimes {
    ns: std::collections::VecDeque<u64>,
    /// Frames timed since the last [`LockTimes::take`].
    timed: u64,
}

impl LockTimes {
    /// At most this many times are kept (8 bytes each).
    pub const KEPT: usize = 4096;

    pub fn record(&mut self, took: Duration) {
        if self.ns.len() == Self::KEPT {
            self.ns.pop_front();
        }
        self.ns.push_back(u64::try_from(took.as_nanos()).unwrap_or(u64::MAX));
        self.timed += 1;
    }

    /// The times kept, in ns, oldest first.
    pub fn times(&self) -> Vec<u64> {
        self.ns.iter().copied().collect()
    }

    /// The report line (`peek: N frames; <what> p50 …`) of the frames timed since the last one, and
    /// a fresh start; `None` if none was. Nearest-rank percentiles, in µs.
    pub fn take(&mut self, what: &str) -> Option<String> {
        if self.timed == 0 {
            return None;
        }
        let mut v = self.times();
        v.sort_unstable();
        let at = |pct: usize| v[(pct * v.len()).div_ceil(100).max(1) - 1] as f64 / 1000.0;
        let line = format!("peek: {} frames; {what} p50 {:.1} us, p99 {:.1} us, max {:.1} us (the last {})", self.timed, at(50), at(99), at(100), v.len());
        *self = Self::default();
        Some(line)
    }
}

struct Entry {
    sink: Sink,
    every: Duration,
    /// When the last frame was taken, and the session's output offset then.
    sent_at: Instant,
    sent_offset: u64,
    /// The next frame's deadline: armed only by output after the last frame.
    due: Option<Instant>,
}

/// Every open peek of a manager (see the module docs). Pure: no clock, no thread, no lock.
#[derive(Default)]
pub struct Book {
    entries: HashMap<(usize, SessionId), Entry>,
}

impl Book {
    /// Starts (or, for one already open, re-paces) `sink`'s peek of session `id`, whose output is at
    /// `delivered` now, the frame the caller sends at once counting as its first.
    pub fn start(&mut self, sink: Sink, id: SessionId, fps: u8, delivered: u64, now: Instant) -> Result<(), Refused> {
        if !(1..=MAX_PEEK_FPS).contains(&fps) {
            return Err(Refused::Fps);
        }
        let key = (sink.conn, id);
        if !self.entries.contains_key(&key) && self.entries.keys().filter(|(c, _)| *c == sink.conn).count() >= MAX_PEEKS {
            return Err(Refused::Full);
        }
        let every = Duration::from_secs(1) / u32::from(fps);
        self.entries.insert(key, Entry { sink, every, sent_at: now, sent_offset: delivered, due: None });
        Ok(())
    }

    /// Stops connection `conn`'s peek of `id`. Whether any peek of `id` is left.
    pub fn stop(&mut self, conn: usize, id: SessionId) -> bool {
        self.entries.remove(&(conn, id));
        self.peeked(id)
    }

    /// Stops every peek of connection `conn` (it is gone): the sessions no peek is left on.
    pub fn forget(&mut self, conn: usize) -> Vec<SessionId> {
        let ids: Vec<SessionId> = self.entries.keys().filter(|(c, _)| *c == conn).map(|(_, id)| *id).collect();
        self.entries.retain(|(c, _), _| *c != conn);
        let mut free: Vec<SessionId> = ids.into_iter().filter(|id| !self.peeked(*id)).collect();
        free.sort_unstable();
        free.dedup();
        free
    }

    pub fn peeked(&self, id: SessionId) -> bool {
        self.entries.keys().any(|(_, s)| *s == id)
    }

    /// Session `id`'s output is at `delivered` at `now`: each of its peeks that has none armed and
    /// is behind is due a frame `every` after its last, or now. The earliest deadline armed here.
    pub fn output(&mut self, id: SessionId, delivered: u64, now: Instant) -> Option<Instant> {
        let mut armed = None;
        for ((_, s), e) in &mut self.entries {
            if *s == id && e.due.is_none() && delivered > e.sent_offset {
                let at = (e.sent_at + e.every).max(now);
                e.due = Some(at);
                armed = Some(armed.map_or(at, |a: Instant| a.min(at)));
            }
        }
        armed
    }

    /// The earliest deadline armed (`None`: nothing is, so nothing need wake).
    pub fn next_due(&self) -> Option<Instant> {
        self.entries.values().filter_map(|e| e.due).min()
    }

    /// Peeks with a deadline armed (tests: none once closed, none while quiet).
    pub fn armed(&self) -> usize {
        self.entries.values().filter(|e| e.due.is_some()).count()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The frames due at `now`, called under the session lock: `look(id)` is the session's output
    /// offset and a copy of its grid (`None`: the session is gone, or has no engine), asked once
    /// per session and only if one of its peeks is behind. Each one taken counts as sent now.
    /// Building and sending them is the caller's, off the lock ([`Sink::send`]).
    pub fn take_due(&mut self, now: Instant, mut look: impl FnMut(SessionId) -> Option<(u64, Grid)>) -> Vec<(Sink, SessionId, Arc<Grid>)> {
        let mut copies: HashMap<SessionId, Option<(u64, Arc<Grid>)>> = HashMap::new();
        let mut out = Vec::new();
        let mut gone = Vec::new();
        for (key, e) in &mut self.entries {
            if !e.due.is_some_and(|at| at <= now) {
                continue;
            }
            e.due = None;
            let id = key.1;
            let Some((delivered, grid)) = copies.entry(id).or_insert_with(|| look(id).map(|(d, g)| (d, Arc::new(g)))).clone() else {
                gone.push(*key);
                continue;
            };
            // Armed by output, but a frame taken since (another trigger) already showed it.
            if delivered <= e.sent_offset {
                continue;
            }
            (e.sent_at, e.sent_offset) = (now, delivered);
            out.push((e.sink.clone(), id, grid));
        }
        for key in gone {
            self.entries.remove(&key);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::engine::Engine;
    use alacritty_terminal::grid::Dimensions;

    const MS: Duration = Duration::from_millis(1);

    fn sink(conn: usize) -> (Sink, Arc<Mutex<Vec<ServerMsg>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = Arc::clone(&got);
        (
            Sink::new(conn, move |m| {
                g.lock().unwrap().push(m);
                true
            }),
            got,
        )
    }

    fn grid(text: &str) -> Grid {
        let mut e = Engine::new(20, 3);
        e.feed(text.as_bytes());
        Grid::copy(&e)
    }

    /// `take_due` with a session at `delivered` showing `text`; how many frames it took.
    fn fire(b: &mut Book, now: Instant, delivered: u64) -> usize {
        b.take_due(now, |_| Some((delivered, grid("x")))).len()
    }

    #[test]
    fn the_screen_is_the_frames_runs_with_a_style_table() {
        let mut e = Engine::new(20, 3);
        e.feed("ab\x1b[1;31mRED\x1b[0m \x1b[7m\x1b[38;2;1;2;3mx\x1b[0m\r\n日e\u{301}\x1b[44m  \x1b[0m\x1b[1;31mR".as_bytes());
        let s = screen(&Frame::build(&Grid::copy(&e)));
        assert_eq!((s.cols, s.rows, s.alt, s.cursor), (20, 3, false, Some([6, 1])));
        assert_eq!(
            s.styles,
            [
                PeekStyle(PeekColour::Default, PeekColour::Default, 0),
                PeekStyle(PeekColour::Index(1), PeekColour::Default, 1),
                PeekStyle(PeekColour::Rgb(1, 2, 3), PeekColour::Default, kaava_ipc::peek::INVERSE),
                PeekStyle(PeekColour::Default, PeekColour::Index(4), 0),
            ],
            "each style once, in the order first used (the second bold red reuses 1)"
        );
        let rows: Vec<Vec<(u16, u16, u32, &str)>> = s.lines.iter().map(|l| l.iter().map(|r| (r.0, r.1, r.2, r.3.as_str())).collect()).collect();
        assert_eq!(rows[0], [(0, 2, 0, "ab"), (2, 3, 1, "RED"), (6, 1, 2, "x")]);
        assert_eq!(rows[1], [(0, 3, 0, "日e\u{301}"), (3, 2, 3, "  "), (5, 1, 1, "R")]);
        assert!(rows[2].is_empty());
    }

    /// The engine's visible rows as `kaava-engine-dump` prints them, as text: each cell's
    /// characters (a blank one a space), a wide glyph's second half nothing (frame.rs's own
    /// differential reads the dump the same way, cell by cell).
    fn dump_rows(e: &Engine) -> Vec<String> {
        let dump = crate::engine::canonical::dump(e);
        let lines: Vec<&str> = dump.lines().filter(|l| l.starts_with("line ")).collect();
        let rows = e.term().grid().screen_lines();
        lines[lines.len() - rows..]
            .iter()
            .map(|l| {
                let mut cells: Vec<(String, u8)> = Vec::new();
                for token in l[7..].split(' ') {
                    let (cell, n) = match token.rsplit_once('*') {
                        Some((c, n)) if n.chars().all(|d| d.is_ascii_digit()) => (c, n.parse::<usize>().unwrap()),
                        _ => (token, 1),
                    };
                    let f: Vec<&str> = cell.split('|').collect();
                    let chars: String = f[0].split('+').filter(|h| !h.is_empty()).map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect();
                    let text = if f[2] == "1" { chars } else { format!(" {chars}") };
                    cells.extend(std::iter::repeat_n((text, f[1].parse().unwrap()), n));
                }
                let mut row = String::new();
                for x in 0..cells.len() {
                    // A wide glyph's second half adds nothing; any other cell is a column.
                    if !(cells[x].1 == 0 && x > 0 && cells[x - 1].1 == 2) {
                        row.push_str(&cells[x].0);
                    }
                }
                row
            })
            .collect()
    }

    /// A screen's rows as text, as the desktop's `screenRows` makes them: each run's text at its
    /// column, the gaps blank.
    fn rows_of(s: &PeekScreen) -> Vec<String> {
        s.lines
            .iter()
            .map(|runs| {
                let (mut out, mut at) = (String::new(), 0);
                for r in runs {
                    out.push_str(&" ".repeat(usize::from(r.0 - at)));
                    out.push_str(&r.3);
                    at = r.0 + r.1;
                }
                out + &" ".repeat(usize::from(s.cols - at))
            })
            .collect()
    }

    const FIXTURES: [&str; 3] = ["claude-like", "flood-tail", "torture"];

    fn fixture_engine(name: &str) -> Engine {
        let stream = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/vt").join(format!("{name}.bin"))).unwrap();
        let mut e = Engine::new(120, 30);
        for chunk in stream.chunks(4096) {
            e.feed(chunk);
        }
        e
    }

    /// Differential: every fixture's screen is the frame it was made from, run for run and style
    /// for style (the frame is the dump's screen: frame.rs), and its rows' text is the dump's.
    #[test]
    fn every_fixtures_screen_is_its_frame_and_the_dumps_text() {
        for name in FIXTURES {
            let e = fixture_engine(name);
            let f = Frame::build(&Grid::copy(&e));
            let s = screen(&f);
            let back: Vec<Vec<(u16, u16, PeekStyle, &str)>> = s.lines.iter().map(|l| l.iter().map(|r| (r.0, r.1, s.styles[r.2 as usize], r.3.as_str())).collect()).collect();
            let want: Vec<Vec<(u16, u16, PeekStyle, &str)>> = f
                .lines
                .iter()
                .map(|l| {
                    l.iter()
                        .map(|r| {
                            let c = |c: Colour| match c {
                                Colour::Default => PeekColour::Default,
                                Colour::Index(i) => PeekColour::Index(i),
                                Colour::Rgb(r, g, b) => PeekColour::Rgb(r, g, b),
                            };
                            (r.col, r.cells, PeekStyle(c(r.style.fg), c(r.style.bg), r.style.attrs), r.text.as_str())
                        })
                        .collect()
                })
                .collect();
            assert_eq!(back, want, "{name}");
            let distinct: std::collections::HashSet<_> = s.styles.iter().collect();
            assert_eq!(distinct.len(), s.styles.len(), "{name}: a style twice in the table");
            assert_eq!(rows_of(&s), dump_rows(&e), "{name}: the rows' text");
        }
    }

    /// The desktop's renderer is checked against these screens (apps/desktop/src/ui/PeekScreen.test.ts):
    /// each fixture's screen and the dump's rows, in `crates/kaava-ipc/fixtures/peek_screens.json`.
    /// The file must be what the engine makes now; `KAAVA_WRITE_FIXTURES=1` writes it again.
    #[test]
    fn the_desktops_screen_fixture_is_the_engines() {
        let screens: Vec<serde_json::Value> = FIXTURES
            .iter()
            .map(|name| {
                let e = fixture_engine(name);
                serde_json::json!({ "name": name, "screen": screen(&Frame::build(&Grid::copy(&e))), "rows": dump_rows(&e) })
            })
            .collect();
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../kaava-ipc/fixtures/peek_screens.json");
        let text = serde_json::to_string(&screens).unwrap() + "\n";
        if std::env::var_os("KAAVA_WRITE_FIXTURES").is_some_and(|v| v == "1") {
            std::fs::write(&path, &text).unwrap();
        }
        let on_disk = std::fs::read_to_string(&path).expect("peek_screens.json: run with KAAVA_WRITE_FIXTURES=1 to write it");
        assert!(on_disk == text, "peek_screens.json is not what the engine makes now: run with KAAVA_WRITE_FIXTURES=1");
    }

    /// The flag bits are the codec's: a stored frame and a live one mean the same.
    #[test]
    fn the_wires_flag_bits_are_the_codecs() {
        use crate::timeline::frame as f;
        use kaava_ipc::peek as p;
        assert_eq!([f::BOLD, f::DIM, f::ITALIC, f::UNDERLINE, f::INVERSE, f::STRIKE, f::HIDDEN], [p::BOLD, p::DIM, p::ITALIC, p::UNDERLINE, p::INVERSE, p::STRIKE, p::HIDDEN]);
    }

    /// No output, no deadline: a started peek arms nothing, and nothing is due however late.
    #[test]
    fn a_quiet_session_arms_nothing() {
        let (mut b, t0) = (Book::default(), Instant::now());
        b.start(sink(1).0, 7, 4, 100, t0).unwrap();
        assert_eq!((b.armed(), b.next_due()), (0, None));
        assert_eq!(fire(&mut b, t0 + Duration::from_secs(60), 100), 0);
        // Output at the offset already shown is no news either (the boundary).
        assert_eq!(b.output(7, 100, t0 + MS), None);
        assert_eq!(b.armed(), 0);
        // One byte more is.
        assert_eq!(b.output(7, 101, t0 + MS), Some(t0 + Duration::from_millis(250)));
    }

    /// A flood: output every 10 ms for 2 s, and the deadlines fired whenever due: 4 frames a second
    /// at most (the first at the start, sent by the caller), each at least 250 ms after the last.
    #[test]
    fn a_flood_gets_at_most_fps_frames_a_second() {
        for (fps, most) in [(4u8, 8usize), (2, 4), (1, 2)] {
            let (mut b, t0) = (Book::default(), Instant::now());
            b.start(sink(1).0, 7, fps, 0, t0).unwrap();
            let mut sent = vec![t0];
            for step in 1..=200u64 {
                let now = t0 + Duration::from_millis(step * 10);
                b.output(7, step, now);
                if b.next_due().is_some_and(|d| d <= now) && fire(&mut b, now, step) == 1 {
                    sent.push(now);
                }
            }
            assert_eq!(sent.len(), most + 1, "fps {fps}: {sent:?}");
            let every = Duration::from_secs(1) / u32::from(fps);
            assert!(sent.windows(2).all(|w| w[1] - w[0] >= every), "fps {fps}");
        }
    }

    /// Output that came while a deadline was armed is in the frame it fires; a frame that showed
    /// it already (output armed, then nothing new) sends nothing.
    #[test]
    fn a_frame_with_no_news_is_not_sent() {
        let (mut b, t0) = (Book::default(), Instant::now());
        b.start(sink(1).0, 7, 4, 0, t0).unwrap();
        b.output(7, 5, t0 + MS);
        // Restarted (a second start) at offset 5: the frame sent then showed it.
        b.start(sink(1).0, 7, 4, 5, t0 + 2 * MS).unwrap();
        b.output(7, 5, t0 + 3 * MS);
        assert_eq!(b.armed(), 0);
        // Armed at 6, but the session is read at 6 only after another frame took it.
        b.output(7, 6, t0 + 4 * MS);
        assert_eq!(b.take_due(t0 + Duration::from_secs(1), |_| Some((5, grid("x")))).len(), 0, "behind what was sent: nothing");
        assert_eq!(b.armed(), 0, "and nothing left armed");
    }

    /// A stop disarms: nothing left armed, nothing due, the session no longer peeked.
    #[test]
    fn a_stop_disarms_its_deadline() {
        let (mut b, t0) = (Book::default(), Instant::now());
        b.start(sink(1).0, 7, 4, 0, t0).unwrap();
        b.start(sink(2).0, 7, 2, 0, t0).unwrap();
        b.output(7, 9, t0 + MS);
        assert_eq!(b.armed(), 2);
        assert!(b.stop(1, 7), "connection 2 still peeks");
        assert_eq!(b.armed(), 1);
        assert!(!b.stop(2, 7));
        assert_eq!((b.armed(), b.next_due(), b.len()), (0, None, 0));
        assert_eq!(fire(&mut b, t0 + Duration::from_secs(5), 9), 0);
    }

    /// At most 4 per connection: the 4th is taken, the 5th refused; another connection has its own
    /// 4; a second start of one already open re-paces it and is not a 5th.
    #[test]
    fn the_fifth_peek_of_a_connection_is_refused() {
        let (mut b, t0) = (Book::default(), Instant::now());
        for id in 1..=4 {
            b.start(sink(1).0, id, 4, 0, t0).unwrap();
        }
        assert_eq!(b.start(sink(1).0, 5, 4, 0, t0), Err(Refused::Full));
        assert_eq!(b.start(sink(1).0, 4, 2, 0, t0), Ok(()), "re-paced");
        assert_eq!(b.start(sink(2).0, 5, 4, 0, t0), Ok(()));
        assert!(!b.stop(1, 4), "no other peek of 4");
        assert_eq!(b.start(sink(1).0, 5, 4, 0, t0), Ok(()), "a slot freed");
        for fps in [0, 5] {
            assert_eq!(b.start(sink(3).0, 1, fps, 0, t0), Err(Refused::Fps), "fps {fps}");
        }
        assert_eq!(b.start(sink(3).0, 1, 1, 0, t0), Ok(()), "fps 1");
    }

    /// A connection gone: its peeks are dropped; the sessions only it peeked are free.
    #[test]
    fn a_connection_gone_forgets_its_peeks() {
        let (mut b, t0) = (Book::default(), Instant::now());
        b.start(sink(1).0, 1, 4, 0, t0).unwrap();
        b.start(sink(1).0, 2, 4, 0, t0).unwrap();
        b.start(sink(2).0, 2, 4, 0, t0).unwrap();
        b.output(1, 3, t0);
        assert_eq!(b.forget(1), [1]);
        assert_eq!((b.len(), b.armed()), (1, 0));
    }

    /// Two connections on one session: the grid is copied once for both.
    #[test]
    fn one_copy_serves_every_peek_of_a_session() {
        let (mut b, t0) = (Book::default(), Instant::now());
        let ((s1, got1), (s2, got2)) = (sink(1), sink(2));
        b.start(s1, 7, 4, 0, t0).unwrap();
        b.start(s2, 7, 4, 0, t0).unwrap();
        b.output(7, 3, t0 + MS);
        let mut looks = 0;
        let due = b.take_due(t0 + Duration::from_secs(1), |_| {
            looks += 1;
            Some((3, grid("hello")))
        });
        assert_eq!((looks, due.len()), (1, 2));
        for (sink, id, grid) in due {
            assert!(sink.send(id, &grid));
        }
        for got in [got1, got2] {
            let got = got.lock().unwrap();
            let [ServerMsg::Peek { session_id: 7, screen }] = got.as_slice() else { panic!("{got:?}") };
            assert_eq!(screen.lines[0][0].3, "hello");
        }
    }

    /// A session that went away while armed: its peeks are dropped, nothing sent.
    #[test]
    fn a_session_gone_drops_its_peeks() {
        let (mut b, t0) = (Book::default(), Instant::now());
        b.start(sink(1).0, 7, 4, 0, t0).unwrap();
        b.output(7, 1, t0);
        assert!(b.take_due(t0 + Duration::from_secs(1), |_| None).is_empty());
        assert!(b.is_empty());
    }

    /// Gate A8's figure: the times under the lock, their nearest-rank p50, p99 and max in µs, the
    /// last KEPT only, and a fresh start after each report.
    #[test]
    fn lock_times_report_their_percentiles_once_and_keep_the_last_ones() {
        const LOCK: &str = "a frame under the session lock";
        let mut t = LockTimes::default();
        assert_eq!(t.take(LOCK), None, "nothing timed: no line");
        for us in 1..=100u64 {
            t.record(Duration::from_micros(us));
        }
        assert_eq!(t.take(LOCK).as_deref(), Some("peek: 100 frames; a frame under the session lock p50 50.0 us, p99 99.0 us, max 100.0 us (the last 100)"));
        assert_eq!(t.take(LOCK), None, "reported once");
        for _ in 0..LockTimes::KEPT + 10 {
            t.record(Duration::from_nanos(700));
        }
        t.record(Duration::from_micros(300));
        assert_eq!(t.times().len(), LockTimes::KEPT);
        assert_eq!(t.times().last(), Some(&300_000));
        let line = t.take("its grid copied").unwrap();
        assert!(line.starts_with(&format!("peek: {} frames; its grid copied p50", LockTimes::KEPT + 11)), "{line}");
        assert!(line.contains("p50 0.7 us") && line.contains("max 300.0 us"), "{line}");
    }
}
