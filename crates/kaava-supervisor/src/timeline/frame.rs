//! A timeline frame (RV9): the visible screen only (the alternate screen when the program is on
//! it), as rows of style runs, never the scrollback.
//!
//! - **Under the session lock** only the visible grid's cells are copied ([`Grid::copy`]): about
//!   3 600 cells for 120 x 30, well inside the 0.5 ms the plan allows (V3).
//! - **Off the lock** (the state thread) the copy is grouped into runs ([`Frame::build`]),
//!   encoded ([`Frame::encode`]), compressed with zstd level 1 and sealed as [`Kind::Frame`]
//!   ([`crate::timeline::store`]).
//! - **A run** is a stretch of cells of one style: its first column, its width in cells and its
//!   text (a wide glyph is one char over two cells, a combining mark joins the char before it).
//!   Blank default cells are left out (a gap between runs is blank), so a quiet screen is small.
//!   A cell the engine keeps as zero-width with content of its own (Kaava P7) is a run of its
//!   own, so the first char of a run always starts a cell.
//! - **A style** is what the picture needs (the Spy plan's Peek): the foreground and background
//!   (default, a palette index or RGB) and bold, dim, italic, underline, inverse, strikethrough
//!   and hidden. Underline colours, links, blink and overline are not kept.
//!
//! Its `Debug` never shows the text: a frame is a session's screen.
//!
//! [`Kind::Frame`]: crate::state::Kind::Frame

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{
        TermMode,
        cell::{Cell, Flags},
    },
    vte::ansi::Color,
};
use anyhow::{Context, Result, bail};

use crate::{
    engine::Engine,
    state::{Db, Kind, OpenError, Sealed},
};

/// The encoding's version: the first byte of [`Frame::encode`].
pub const ENCODING: u8 = 1;

/// A sealed frame's format: [`Frame::encode`], zstd level 1, AES-256-GCM ([`Kind::Frame`]).
pub const FORMAT: u32 = 1;
const ZSTD_LEVEL: i32 = 1;
/// The most a frame's encoding can take: 1000 x 500 cells of 4-byte text with a run each (far
/// more than any real one; a damaged record that claims more is refused).
const MAX_RAW: usize = 24 << 20;

/// What sealing a frame made: the record, and its size before compression.
pub struct SealedFrame {
    pub sealed: Sealed,
    pub raw: usize,
}

/// Seals `f` for `id` (the row it goes in: see `timeline::store`), under today's key.
pub fn seal(db: &mut Db, id: &str, f: &Frame) -> Result<SealedFrame> {
    // Live tabs' keys masked in each run's text, char for char, so the runs keep their widths
    // (AP11). A key split across two runs (a style change inside it) or two rows is not seen.
    let r = crate::state::redact::global();
    let masked;
    let f = if r.holders() == 0 {
        f
    } else {
        let mut m = f.clone();
        for run in m.lines.iter_mut().flatten() {
            if let std::borrow::Cow::Owned(t) = r.scrub_str(&run.text) {
                run.text = t;
            }
        }
        masked = m;
        &masked
    };
    let raw = f.encode();
    let compressed = zstd::bulk::compress(&raw, ZSTD_LEVEL).context("compress a frame")?;
    Ok(SealedFrame { sealed: db.seal(Kind::Frame, FORMAT, id, &compressed)?, raw: raw.len() })
}

/// The frame [`seal`] sealed for `id`: [`OpenError::Unreadable`] if its key is gone,
/// [`OpenError::Damaged`] if it is not that record or will not decode.
pub fn open(db: &Db, sealed: &Sealed, format: u32, id: &str) -> Result<Frame, OpenError> {
    if format != FORMAT {
        return Err(OpenError::Damaged);
    }
    let compressed = db.open_sealed(sealed, Kind::Frame, format, id)?;
    let raw = zstd::bulk::decompress(&compressed, MAX_RAW).map_err(|_| OpenError::Damaged)?;
    Frame::decode(&raw).map_err(|_| OpenError::Damaged)
}

/// A colour as the picture draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Colour {
    /// The terminal's own foreground or background.
    #[default]
    Default,
    /// A palette index, 0-255.
    Index(u8),
    Rgb(u8, u8, u8),
}

pub const BOLD: u8 = 1;
pub const DIM: u8 = 2;
pub const ITALIC: u8 = 4;
pub const UNDERLINE: u8 = 8;
pub const INVERSE: u8 = 16;
pub const STRIKE: u8 = 32;
pub const HIDDEN: u8 = 64;

/// A run's style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Style {
    pub fg: Colour,
    pub bg: Colour,
    /// [`BOLD`], [`DIM`], ...
    pub attrs: u8,
}

/// Cells of one style, side by side.
#[derive(Clone, PartialEq, Eq)]
pub struct Run {
    pub col: u16,
    /// Its width in cells.
    pub cells: u16,
    pub style: Style,
    pub text: String,
}

/// The visible screen, as rows of runs.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub cols: u16,
    pub rows: u16,
    /// The program is on the alternate screen.
    pub alt: bool,
    /// The cursor (column, row), if it is shown.
    pub cursor: Option<(u16, u16)>,
    /// One per row, top first.
    pub lines: Vec<Vec<Run>>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let runs: usize = self.lines.iter().map(Vec::len).sum();
        let chars: usize = self.lines.iter().flatten().map(|r| r.text.chars().count()).sum();
        f.debug_struct("Frame")
            .field("cols", &self.cols)
            .field("rows", &self.rows)
            .field("alt", &self.alt)
            .field("cursor", &self.cursor)
            .field("text", &format_args!("<{runs} runs, {chars} chars>"))
            .finish()
    }
}

impl std::fmt::Debug for Run {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Run {{ col: {}, cells: {}, style: {:?}, text: <{} chars> }}", self.col, self.cells, self.style, self.text.chars().count())
    }
}

/// The visible grid as copied under the session lock: its cells and nothing else.
#[derive(Clone)]
pub struct Grid {
    cols: u16,
    rows: u16,
    alt: bool,
    cursor: Option<(u16, u16)>,
    /// Row by row, `cols` each.
    cells: Vec<Cell>,
}

impl std::fmt::Debug for Grid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Grid {{ {}x{}, alt: {}, <{} cells> }}", self.cols, self.rows, self.alt, self.cells.len())
    }
}

impl Grid {
    /// The visible screen of `e`, which the caller has settled (`Engine::settle`). The only work
    /// done under the session lock: a copy of `cols` x `rows` cells.
    pub fn copy(e: &Engine) -> Self {
        let term = e.term();
        let grid = term.grid();
        let (cols, rows) = (grid.columns(), grid.screen_lines());
        let mut cells = Vec::with_capacity(cols * rows);
        for y in 0..rows as i32 {
            let row = &grid[Line(y)];
            cells.extend((0..cols).map(|x| row[Column(x)].clone()));
        }
        let mode = *term.mode();
        let point = grid.cursor.point;
        let cursor = mode.contains(TermMode::SHOW_CURSOR).then_some((point.column.0.min(cols - 1) as u16, point.line.0.clamp(0, rows as i32 - 1) as u16));
        Self { cols: cols as u16, rows: rows as u16, alt: mode.contains(TermMode::ALT_SCREEN), cursor, cells }
    }

    /// The newest `history` rows above the screen, then the screen, as one grid; and which rows
    /// the terminal wrapped into the next (Kaava Remote's view). The same rules as [`Self::copy`].
    pub fn copy_with_history(e: &Engine, history: u16) -> (Self, Vec<bool>) {
        let term = e.term();
        let grid = term.grid();
        let (cols, rows) = (grid.columns(), grid.screen_lines());
        let above = usize::from(history).min(grid.history_size());
        let (mut cells, mut wraps) = (Vec::with_capacity(cols * (above + rows)), Vec::with_capacity(above + rows));
        for y in -(above as i32)..rows as i32 {
            let row = &grid[Line(y)];
            cells.extend((0..cols).map(|x| row[Column(x)].clone()));
            wraps.push(row[Column(cols - 1)].flags.contains(Flags::WRAPLINE));
        }
        let mode = *term.mode();
        let point = grid.cursor.point;
        let cursor = mode.contains(TermMode::SHOW_CURSOR).then_some((point.column.0.min(cols - 1) as u16, above as u16 + point.line.0.clamp(0, rows as i32 - 1) as u16));
        (Self { cols: cols as u16, rows: (above + rows) as u16, alt: mode.contains(TermMode::ALT_SCREEN), cursor, cells }, wraps)
    }

    /// The cursor as `[column, screen row]`, the screen being below `history` rows.
    pub fn cursor_row(&self, history: u16) -> Option<[u16; 2]> {
        self.cursor.map(|(x, y)| [x, y - history])
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }
}

fn colour(c: Color) -> Colour {
    match c {
        Color::Named(n) if (n as usize) < 16 => Colour::Index(n as u8),
        Color::Named(_) => Colour::Default,
        Color::Indexed(i) => Colour::Index(i),
        Color::Spec(rgb) => Colour::Rgb(rgb.r, rgb.g, rgb.b),
    }
}

fn style_of(c: &Cell) -> Style {
    let mut attrs = 0;
    for (flag, bit) in [
        (Flags::BOLD, BOLD),
        (Flags::DIM, DIM),
        (Flags::ITALIC, ITALIC),
        (Flags::ALL_UNDERLINES, UNDERLINE),
        (Flags::INVERSE, INVERSE),
        (Flags::STRIKEOUT, STRIKE),
        (Flags::HIDDEN, HIDDEN),
    ] {
        if c.flags.intersects(flag) {
            attrs |= bit;
        }
    }
    Style { fg: colour(c.fg), bg: colour(c.bg), attrs }
}

/// What one cell adds to a row: its text (with its combining marks), its width in cells, and
/// whether it must stand alone (a zero-width cell with content: see the module docs). `None`: it
/// adds nothing (the second half of a wide glyph).
fn cell_text(row: &[Cell], x: usize) -> Option<(String, u16, bool)> {
    let c = &row[x];
    if c.flags.contains(Flags::WIDE_CHAR_SPACER) && x > 0 && row[x - 1].flags.contains(Flags::WIDE_CHAR) {
        return None;
    }
    let mut text = String::new();
    let special = c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
    if c.flags.contains(Flags::WRITTEN) && !special {
        text.push(if c.c == '\t' { ' ' } else { c.c });
    } else {
        text.push(' ');
    }
    text.extend(c.zerowidth().unwrap_or_default());
    let width = if c.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
    Some((text, width, c.flags.contains(Flags::ZERO_WIDTH)))
}

impl Frame {
    /// Rows of runs from a copied grid (off the session lock).
    pub fn build(g: &Grid) -> Self {
        let cols = g.cols as usize;
        let mut lines = Vec::with_capacity(g.rows as usize);
        for y in 0..g.rows as usize {
            let row = &g.cells[y * cols..(y + 1) * cols];
            let mut runs: Vec<Run> = Vec::new();
            let mut alone = false;
            for x in 0..cols {
                let Some((text, width, own)) = cell_text(row, x) else { continue };
                let style = style_of(&row[x]);
                match runs.last_mut() {
                    Some(r) if r.style == style && !own && !alone && usize::from(r.col + r.cells) == x => {
                        r.text.push_str(&text);
                        r.cells += width;
                    }
                    _ => runs.push(Run { col: x as u16, cells: width, style, text }),
                }
                alone = own;
            }
            // Blank default cells are left out: a gap between runs is blank.
            runs.retain_mut(|r| {
                if r.style != Style::default() {
                    return true;
                }
                let lead = r.text.len() - r.text.trim_start_matches(' ').len();
                let trail = r.text.len() - r.text.trim_end_matches(' ').len();
                if lead == r.text.len() {
                    return false;
                }
                r.text.truncate(r.text.len() - trail);
                r.text.drain(..lead);
                r.col += lead as u16;
                r.cells -= (lead + trail) as u16;
                true
            });
            lines.push(runs);
        }
        Frame { cols: g.cols, rows: g.rows, alt: g.alt, cursor: g.cursor, lines }
    }

    /// The frame's bytes (format [`ENCODING`]): a style table, then each row's runs. See
    /// [`Self::decode`].
    pub fn encode(&self) -> Vec<u8> {
        let mut styles: Vec<Style> = Vec::new();
        let mut index = std::collections::HashMap::new();
        for r in self.lines.iter().flatten() {
            index.entry(r.style).or_insert_with(|| {
                styles.push(r.style);
                styles.len() - 1
            });
        }
        let mut out = Vec::with_capacity(256 + self.lines.iter().flatten().map(|r| r.text.len() + 6).sum::<usize>());
        out.push(ENCODING);
        out.extend_from_slice(&self.cols.to_le_bytes());
        out.extend_from_slice(&self.rows.to_le_bytes());
        out.push(u8::from(self.alt) | (u8::from(self.cursor.is_some()) << 1));
        let (cx, cy) = self.cursor.unwrap_or((0, 0));
        out.extend_from_slice(&cx.to_le_bytes());
        out.extend_from_slice(&cy.to_le_bytes());
        varint(&mut out, styles.len() as u64);
        for s in &styles {
            put_colour(&mut out, s.fg);
            put_colour(&mut out, s.bg);
            out.push(s.attrs);
        }
        for line in &self.lines {
            varint(&mut out, line.len() as u64);
            for r in line {
                varint(&mut out, u64::from(r.col));
                varint(&mut out, u64::from(r.cells));
                varint(&mut out, index[&r.style] as u64);
                varint(&mut out, r.text.len() as u64);
                out.extend_from_slice(r.text.as_bytes());
            }
        }
        out
    }

    /// The frame [`Self::encode`] wrote. Anything else (cut short, a run past the row, text that
    /// is not UTF-8, bytes left over) is an error.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader { bytes, at: 0 };
        if r.byte()? != ENCODING {
            bail!("not a timeline frame of encoding {ENCODING}");
        }
        let cols = r.u16()?;
        let rows = r.u16()?;
        let flags = r.byte()?;
        let (cx, cy) = (r.u16()?, r.u16()?);
        if cols == 0 || rows == 0 || cols > crate::engine::MAX_COLS || rows > crate::engine::MAX_ROWS || flags > 3 {
            bail!("a frame's header is out of range");
        }
        let n = r.count(cols as usize * rows as usize + 1)?;
        let mut styles = Vec::with_capacity(n);
        for _ in 0..n {
            let fg = r.colour()?;
            let bg = r.colour()?;
            styles.push(Style { fg, bg, attrs: r.byte()? });
        }
        let mut lines = Vec::with_capacity(rows as usize);
        for _ in 0..rows {
            let n = r.count(cols as usize)?;
            let mut runs = Vec::with_capacity(n);
            let mut end = 0u32;
            for _ in 0..n {
                let col = r.count(cols as usize)? as u32;
                let cells = r.count(cols as usize)? as u32;
                let style = *styles.get(r.count(styles.len())?).ok_or_else(|| anyhow::anyhow!("a run's style is not in the table"))?;
                if col < end || col + cells > u32::from(cols) || cells == 0 {
                    bail!("a run outside its row");
                }
                end = col + cells;
                let len = r.count(bytes.len())?;
                let text = std::str::from_utf8(r.take(len)?)?.to_owned();
                runs.push(Run { col: col as u16, cells: cells as u16, style, text });
            }
            lines.push(runs);
        }
        if r.at != bytes.len() {
            bail!("bytes after a frame");
        }
        let cursor = (flags & 2 != 0).then_some((cx, cy));
        Ok(Frame { cols, rows, alt: flags & 1 != 0, cursor, lines })
    }
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn put_colour(out: &mut Vec<u8>, c: Colour) {
    match c {
        Colour::Default => out.push(0),
        Colour::Index(i) => out.extend_from_slice(&[1, i]),
        Colour::Rgb(r, g, b) => out.extend_from_slice(&[2, r, g, b]),
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let Some(s) = self.bytes.get(self.at..self.at.saturating_add(n)) else { bail!("a frame cut short") };
        self.at += n;
        Ok(s)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn varint(&mut self) -> Result<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        bail!("a frame's number is too long")
    }

    /// A number at most `max`.
    fn count(&mut self, max: usize) -> Result<usize> {
        let v = self.varint()?;
        if v > max as u64 {
            bail!("a frame's number is out of range");
        }
        Ok(v as usize)
    }

    fn colour(&mut self) -> Result<Colour> {
        Ok(match self.byte()? {
            0 => Colour::Default,
            1 => Colour::Index(self.byte()?),
            2 => {
                let c = self.take(3)?;
                Colour::Rgb(c[0], c[1], c[2])
            }
            _ => bail!("a frame's colour is not one"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{canonical, width};

    const COLS: u16 = 120;
    const ROWS: u16 = 30;
    const FIXTURES: [&str; 3] = ["claude-like", "flood-tail", "torture"];

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/vt").join(format!("{name}.bin"))).unwrap()
    }

    fn engine(stream: &[u8], cols: u16, rows: u16) -> Engine {
        let mut e = Engine::new(cols, rows);
        for chunk in stream.chunks(4096) {
            e.feed(chunk);
        }
        e
    }

    fn frame_of(e: &Engine) -> Frame {
        Frame::build(&Grid::copy(e))
    }

    /// A cell as the differential compares it: text, width, fg, bg, attributes.
    type CellView = (String, u8, String, String, u8);

    /// A frame back to its cells: (text, width, fg, bg, attrs) per column, a wide glyph's second
    /// half as ("", 0). Blank cells are a default space.
    fn cells(f: &Frame) -> Vec<Vec<CellView>> {
        let col = |c: Colour| match c {
            Colour::Default => "d".to_owned(),
            Colour::Index(i) => format!("p{i}"),
            Colour::Rgb(r, g, b) => format!("r{r:02x}{g:02x}{b:02x}"),
        };
        f.lines
            .iter()
            .map(|runs| {
                let mut row = vec![(" ".to_owned(), 1, "d".to_owned(), "d".to_owned(), 0); f.cols as usize];
                for r in runs {
                    let mut x = r.col as usize;
                    let mut first = true;
                    let mut cell: Option<usize> = None;
                    for ch in r.text.chars() {
                        let w = width::char_width(ch).unwrap_or(1);
                        if w == 0 && !first {
                            row[cell.unwrap()].0.push(ch);
                            continue;
                        }
                        let w = w.max(1);
                        row[x] = (ch.to_string(), w as u8, col(r.style.fg), col(r.style.bg), r.style.attrs);
                        cell = Some(x);
                        if w == 2 {
                            row[x + 1] = (String::new(), 0, col(r.style.fg), col(r.style.bg), r.style.attrs);
                        }
                        x += w;
                        first = false;
                    }
                    assert_eq!(x, (r.col + r.cells) as usize, "a run's text does not fill its cells");
                }
                row
            })
            .collect()
    }

    /// The canonical dump's (`kaava-engine-dump`'s text) visible rows, in the same shape.
    fn dumped(e: &Engine) -> Vec<Vec<CellView>> {
        let dump = canonical::dump(e);
        let lines: Vec<&str> = dump.lines().filter(|l| l.starts_with("line ")).collect();
        let rows = e.term().grid().screen_lines();
        lines[lines.len() - rows..]
            .iter()
            .map(|l| {
                let mut row = Vec::new();
                for token in l[7..].split(' ') {
                    let (cell, n) = match token.rsplit_once('*') {
                        Some((c, n)) if n.chars().all(|d| d.is_ascii_digit()) => (c, n.parse::<usize>().unwrap()),
                        _ => (token, 1),
                    };
                    let f: Vec<&str> = cell.split('|').collect();
                    let chars: String = f[0].split('+').filter(|h| !h.is_empty()).map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect();
                    let (width, written): (u8, bool) = (f[1].parse().unwrap(), f[2] == "1");
                    let text = if written { chars } else { format!(" {chars}") };
                    let mut attrs = 0;
                    for (letter, bit) in [('b', BOLD), ('d', DIM), ('i', ITALIC), ('u', UNDERLINE), ('v', INVERSE), ('s', STRIKE), ('h', HIDDEN)] {
                        if f[5].contains(letter) {
                            attrs |= bit;
                        }
                    }
                    for _ in 0..n {
                        row.push((text.clone(), width, f[3].to_owned(), f[4].to_owned(), attrs));
                    }
                }
                // A cell the dump gives width 0 that is no wide glyph's second half is a column
                // of its own in the picture.
                for x in 0..row.len() {
                    if row[x].1 == 0 && !(x > 0 && row[x - 1].1 == 2) {
                        row[x].1 = 1;
                    }
                    if row[x].1 == 0 {
                        row[x].0.clear();
                    }
                }
                row
            })
            .collect()
    }

    /// Differential: every fixture's frame is the engine's visible screen as `kaava-engine-dump`
    /// prints it, cell by cell: text, width, colours and the kept attributes.
    #[test]
    fn every_fixtures_frame_is_the_dumps_visible_screen() {
        for name in FIXTURES {
            let e = engine(&fixture(name), COLS, ROWS);
            let f = frame_of(&e);
            let (got, want) = (cells(&f), dumped(&e));
            assert_eq!(got.len(), ROWS as usize, "{name}");
            for (y, (g, w)) in got.iter().zip(&want).enumerate() {
                assert_eq!(g, w, "{name}: row {y} differs from the dump");
            }
        }
    }

    #[test]
    fn styles_wide_glyphs_and_combining_marks_are_runs() {
        let mut e = Engine::new(20, 3);
        e.feed("ab\x1b[1;31mRED\x1b[0m \x1b[7m\x1b[38;2;1;2;3mx\x1b[0m\r\n日e\u{301}\x1b[44m  \x1b[0m".as_bytes());
        let f = frame_of(&e);
        let line0: Vec<(u16, u16, &str, Style)> = f.lines[0].iter().map(|r| (r.col, r.cells, r.text.as_str(), r.style)).collect();
        assert_eq!(
            line0,
            [
                (0, 2, "ab", Style::default()),
                (2, 3, "RED", Style { fg: Colour::Index(1), bg: Colour::Default, attrs: BOLD }),
                (6, 1, "x", Style { fg: Colour::Rgb(1, 2, 3), bg: Colour::Default, attrs: INVERSE }),
            ]
        );
        let line1: Vec<(u16, u16, &str)> = f.lines[1].iter().map(|r| (r.col, r.cells, r.text.as_str())).collect();
        assert_eq!(line1, [(0, 3, "日e\u{301}"), (3, 2, "  ")], "a wide glyph is one char over two cells; a blue blank is kept");
        assert_eq!(f.lines[2], [], "a blank row has no runs");
        assert_eq!(f.cursor, Some((5, 1)));
    }

    /// Kaava P7: a combining mark that joins nothing is a cell of its own; the glyphs after it
    /// stay in their columns (the differential, on a screen made for it).
    #[test]
    fn a_zero_width_cell_keeps_its_column() {
        let mut e = Engine::new(10, 2);
        e.feed("\u{301}ab".as_bytes());
        let f = frame_of(&e);
        let runs: Vec<(u16, u16, &str)> = f.lines[0].iter().map(|r| (r.col, r.cells, r.text.as_str())).collect();
        assert_eq!(runs, [(0, 1, "\u{301}"), (1, 2, "ab")]);
        assert_eq!(cells(&f), dumped(&e));
    }

    #[test]
    fn the_alternate_screen_is_the_frame_when_the_program_is_on_it() {
        let mut e = Engine::new(20, 3);
        e.feed(b"main screen\x1b[?1049h\x1b[Halt screen\x1b[?25l");
        let f = frame_of(&e);
        assert!(f.alt);
        assert_eq!(f.lines[0][0].text, "alt screen");
        assert_eq!(f.cursor, None, "a hidden cursor");
        e.feed(b"\x1b[?1049l\x1b[?25h");
        let f = frame_of(&e);
        assert!(!f.alt);
        assert_eq!(f.lines[0][0].text, "main screen");
    }

    /// RV9: the scrollback is never in a frame. A screen with 5 000 lines of history above it is
    /// as big as one with none (the boundary: the oldest visible row is in, the one above it out).
    #[test]
    fn the_scrollback_is_never_in_a_frame() {
        let mut long = Vec::new();
        for i in 0..5000 {
            long.extend_from_slice(format!("history line {i:05} with some words on it\r\n").as_bytes());
        }
        let e = engine(&long, 80, 24);
        let f = frame_of(&e);
        let text: Vec<String> = f.lines.iter().map(|l| l.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(text[0], "history line 04977 with some words on it", "the top visible row");
        assert!(!text.iter().any(|t| t.contains("04976")), "the row above the screen is in the frame");
        let bytes = f.encode();
        assert!(bytes.len() < 24 * 60, "{} bytes: more than a screen", bytes.len());
    }

    #[test]
    fn a_frame_round_trips_byte_for_byte() {
        for name in FIXTURES {
            let f = frame_of(&engine(&fixture(name), COLS, ROWS));
            let bytes = f.encode();
            let back = Frame::decode(&bytes).unwrap();
            assert_eq!(back, f, "{name}");
            assert_eq!(back.encode(), bytes, "{name}");
        }
    }

    #[test]
    fn a_damaged_frame_is_refused_never_misread() {
        let f = frame_of(&engine(&fixture("claude-like"), COLS, ROWS));
        let bytes = f.encode();
        for len in [0, 1, 5, bytes.len() / 2, bytes.len() - 1] {
            assert!(Frame::decode(&bytes[..len]).is_err(), "cut to {len}");
        }
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(Frame::decode(&extra).is_err(), "a byte left over");
        let mut version = bytes.clone();
        version[0] = 2;
        assert!(Frame::decode(&version).is_err(), "another encoding");
        // A run that would end past its row.
        let one = Frame { cols: 4, rows: 1, alt: false, cursor: None, lines: vec![vec![Run { col: 2, cells: 2, style: Style::default(), text: "ab".into() }]] };
        let mut b = one.encode();
        assert_eq!(Frame::decode(&b).unwrap(), one, "the boundary: a run ending at the last column");
        // The row ends `1, col 2, cells 2, style 0, len 2, "ab"`.
        let at = b.len() - 5;
        assert_eq!(b[at], 2);
        b[at] = 3; // 3 cells from column 2: past 4 columns
        assert!(Frame::decode(&b).is_err(), "a run past its row");
    }

    /// V9's grep for one frame: sealed, a marker on the screen is in no byte of the record (UTF-8
    /// or UTF-16LE); it opens to the same frame, and only as the record it is.
    #[test]
    fn a_sealed_frame_holds_no_plaintext_and_opens_only_as_itself() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = Db::open(dir.path(), crate::state::system_clock()).unwrap();
        let mut e = Engine::new(80, 24);
        e.feed(b"\x1b[32mMARKER-7f3a9c\x1b[0m on the screen\r\n");
        let f = frame_of(&e);
        let s = seal(&mut db, "row-a", &f).unwrap();
        let utf16: Vec<u8> = "MARKER-7f3a9c".encode_utf16().flat_map(u16::to_le_bytes).collect();
        for needle in [&b"MARKER-7f3a9c"[..], &utf16, b"MARKER"] {
            assert!(!s.sealed.record.windows(needle.len()).any(|w| w == needle), "plaintext in a sealed frame");
        }
        assert_eq!(open(&db, &s.sealed, FORMAT, "row-a").unwrap(), f);
        assert_eq!(open(&db, &s.sealed, FORMAT, "row-b"), Err(OpenError::Damaged), "moved to another row");
        assert_eq!(open(&db, &s.sealed, 2, "row-a"), Err(OpenError::Damaged), "another format");
        assert_eq!(db.open_sealed(&s.sealed, Kind::Snapshot, FORMAT, "row-a"), Err(OpenError::Damaged), "opened as a screen");
    }

    /// §2.5's sizes, measured: a frame of each fixture as stored (encoded, zstd 1, sealed). The
    /// budget's arithmetic: 60 working frames an hour and their events at the largest fixture's
    /// size stay under 150 KB.
    #[test]
    fn stored_frames_are_within_the_hourly_budget() {
        let dir = tempfile::tempdir().unwrap();
        let (mut db, _) = Db::open(dir.path(), crate::state::system_clock()).unwrap();
        let mut largest = 0;
        for name in FIXTURES {
            let f = frame_of(&engine(&fixture(name), COLS, ROWS));
            let s = seal(&mut db, "row", &f).unwrap();
            println!("{name}: {} bytes encoded, {} stored", s.raw, s.sealed.record.len());
            largest = largest.max(s.sealed.record.len());
        }
        // 60 working frames, a turn end and a prompt every 5 minutes, a Needs you, an exit.
        let per_hour = largest * (60 + 12 + 12 + 2);
        assert!(per_hour <= 150_000, "{per_hour} bytes an hour at {largest} a frame");
    }

    #[test]
    fn a_frames_debug_never_shows_the_screen() {
        let mut e = Engine::new(20, 2);
        e.feed(b"a secret token");
        let f = frame_of(&e);
        let shown = format!("{f:?} {:?} {:?}", f.lines, Grid::copy(&e));
        assert!(!shown.contains("secret"), "{shown}");
    }

    /// V3: the copy under the session lock. 0.5 ms p99 in an optimized build (the plan's budget);
    /// a debug build is held to 10x that, and prints what it took. Each of the 200 samples is the
    /// least of 5 copies: a copy the scheduler preempted on a loaded machine is not the copy's
    /// cost (its time is the other process's), and a copy that is slow every time stays slow in
    /// its least.
    #[test]
    fn the_copy_under_the_lock_is_within_budget() {
        let e = engine(&fixture("claude-like"), COLS, ROWS);
        let mut times: Vec<std::time::Duration> = (0..200)
            .map(|_| {
                (0..5)
                    .map(|_| {
                        let t = std::time::Instant::now();
                        let g = Grid::copy(&e);
                        let d = t.elapsed();
                        std::hint::black_box(g);
                        d
                    })
                    .min()
                    .unwrap()
            })
            .collect();
        times.sort();
        let p99 = times[198];
        let budget = std::time::Duration::from_micros(if cfg!(debug_assertions) { 5000 } else { 500 });
        println!("frame copy at 120x30: median {:?}, p99 {:?}", times[100], p99);
        assert!(p99 <= budget, "p99 {p99:?} over {budget:?}");
    }
}
