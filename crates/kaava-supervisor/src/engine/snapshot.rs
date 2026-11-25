//! Screen snapshots: the engine's state as a VT stream that rebuilds it in a terminal just reset
//! (`ESC c`). This part is the row writer, shared with the cold history.
use std::io::Write as _;

use alacritty_terminal::{
    grid::{Charsets, Dimensions, Grid, Row},
    index::{Column, Line},
    term::{
        Term, TermMode,
        cell::{Cell, Flags, Hyperlink},
    },
    vte::ansi::{CharsetIndex, Color, CursorShape, NamedColor, StandardCharset},
};

use super::{Silent, cold::Cold};

/// The cell flags a pen carries (the rest are layout: wide chars, wrapping, `WRITTEN`).
const PEN_FLAGS: Flags = Flags::BOLD
    .union(Flags::DIM)
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::BLINK)
    .union(Flags::INVERSE)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT)
    .union(Flags::OVERLINE)
    .union(Flags::PROTECTED);

/// The attributes SGR sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
    underline_color: Option<Color>,
}

impl Default for Pen {
    fn default() -> Self {
        Self { fg: Color::Named(NamedColor::Foreground), bg: Color::Named(NamedColor::Background), flags: Flags::empty(), underline_color: None }
    }
}

impl Pen {
    pub(crate) fn of(cell: &Cell) -> Self {
        Self { fg: cell.fg, bg: cell.bg, flags: cell.flags & PEN_FLAGS, underline_color: cell.underline_color() }
    }

    /// `SGR 0;…`: from any pen to this one.
    pub(crate) fn write_sgr(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"\x1b[0");
        for (flag, sgr) in [
            (Flags::BOLD, &b";1"[..]),
            (Flags::DIM, b";2"),
            (Flags::ITALIC, b";3"),
            (Flags::UNDERLINE, b";4"),
            (Flags::DOUBLE_UNDERLINE, b";4:2"),
            (Flags::UNDERCURL, b";4:3"),
            (Flags::DOTTED_UNDERLINE, b";4:4"),
            (Flags::DASHED_UNDERLINE, b";4:5"),
            (Flags::BLINK, b";5"),
            (Flags::INVERSE, b";7"),
            (Flags::HIDDEN, b";8"),
            (Flags::STRIKEOUT, b";9"),
            (Flags::OVERLINE, b";53"),
        ] {
            if self.flags.contains(flag) {
                out.extend_from_slice(sgr);
            }
        }
        color(out, self.fg, Layer::Fg);
        color(out, self.bg, Layer::Bg);
        if let Some(c) = self.underline_color {
            color(out, c, Layer::Underline);
        }
        out.push(b'm');
        // DECSCA 1 (P21): SGR 0 ends it.
        if self.flags.contains(Flags::PROTECTED) {
            out.extend_from_slice(b"\x1b[1\"q");
        }
    }
}

#[derive(Clone, Copy)]
enum Layer {
    Fg,
    Bg,
    Underline,
}

/// Appends `n` in decimal (the row writer's hot path: `write!` costs more than the cells).
pub(crate) fn push_num(out: &mut Vec<u8>, mut n: usize) {
    let mut buf = [0u8; 20];
    let mut at = buf.len();
    loop {
        at -= 1;
        buf[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&buf[at..]);
}

/// `;n`.
fn param(out: &mut Vec<u8>, n: usize) {
    out.push(b';');
    push_num(out, n);
}

/// `CSI n <final>`.
fn csi_n(out: &mut Vec<u8>, n: usize, last: u8) {
    out.extend_from_slice(b"\x1b[");
    push_num(out, n);
    out.push(last);
}

fn color(out: &mut Vec<u8>, c: Color, layer: Layer) {
    let extended = match layer {
        Layer::Fg => 38,
        Layer::Bg => 48,
        Layer::Underline => 58,
    };
    match c {
        Color::Named(n) if (n as usize) < 16 => {
            let n = n as usize;
            match layer {
                Layer::Fg if n < 8 => param(out, 30 + n),
                Layer::Fg => param(out, 90 + n - 8),
                Layer::Bg if n < 8 => param(out, 40 + n),
                Layer::Bg => param(out, 100 + n - 8),
                Layer::Underline => {
                    out.extend_from_slice(b";58;5");
                    param(out, n);
                }
            }
        }
        // The default colours (SGR 39 / 49 / 59): nothing, after the leading 0.
        Color::Named(_) => {}
        Color::Indexed(i) => {
            param(out, extended);
            param(out, 5);
            param(out, i as usize);
        }
        Color::Spec(rgb) => {
            param(out, extended);
            param(out, 2);
            for v in [rgb.r, rgb.g, rgb.b] {
                param(out, v as usize);
            }
        }
    }
}

/// An OSC 8 link as the snapshot writes it.
fn open_link(out: &mut Vec<u8>, link: &Hyperlink) {
    // alacritty names links that came without an `id` "<n>_alacritty", from a process-wide
    // counter: those are written without one (as they came), which keeps snapshots deterministic.
    // An `id` the application gave is kept, whatever it is (P8 tells the two apart).
    out.extend_from_slice(b"\x1b]8;");
    if !link.id_is_generated() {
        out.extend_from_slice(b"id=");
        push_clean(out, link.id());
    }
    out.push(b';');
    push_clean(out, link.uri());
    out.extend_from_slice(b"\x1b\\");
}

/// Appends a string from an OSC (a title, a link's URI or id) without its control characters:
/// C0, DEL and C1. The engine keeps characters xterm.js would have ended the string at or acted
/// on (U+009C ST, U+009B CSI, U+009D OSC); written back as they are, they would act when the
/// snapshot is drawn (clear the screen, set the clipboard).
fn push_clean(out: &mut Vec<u8>, s: &str) {
    for c in s.chars().filter(|&c| !(c < ' ' || ('\x7f'..='\u{9f}').contains(&c))) {
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
}

const CLOSE_LINK: &[u8] = b"\x1b]8;;\x1b\\";

/// Writes rows: the pen and the link carry from one row to the next within a logical line.
#[derive(Clone)]
pub(crate) struct Rows {
    /// The pen the output leaves set; `None`: not known, so the next cell writes its own.
    pen: Option<Pen>,
    link: Option<Hyperlink>,
    /// The last row written continues on the next one.
    open: bool,
    /// The last row ended by wrapping with a wide char (see `row`) printed in this background.
    wrap_fill: Option<Color>,
    /// The cold writer (`cold_row`): erased cells not written yet, of one background; a run
    /// goes on across the rows of a logical line.
    gap: Option<(usize, Color)>,
    /// The cold writer: the last row ended with an erased cell that may be a placeholder.
    placeholder: bool,
    /// The cold writer: the last row ended with a null cell that keeps a pen (and link), not
    /// written yet: the placeholder of a wide char that did not fit if the next row starts with
    /// one, else a cell of the line.
    pen_null_tail: Option<(Pen, Option<Hyperlink>)>,
    /// The SGR of the last pens written (`set_pen`).
    sgr: Vec<(Pen, Vec<u8>)>,
    /// The url ids of links xterm.js has dropped (P13): their cells are written without them.
    dead: Vec<u32>,
    /// The cold writer: each link opened is marked with its url id ([`GAP_LINK`]), for
    /// [`render_cold`] to write it only while xterm.js still has it.
    ids: bool,
    /// A dead link may be made (`dead_link`): the main screen is the active one, and its saved
    /// cursor is written after the rows.
    dead_ok: bool,
    /// The cursor is at a pending wrap (a row entered by a wrap, before its first cell is printed),
    /// which `?1049l`'s DECRC would end.
    at_wrap: bool,
    /// `dead_link` took the saved cursor's slot: the saved cursor is written however it is.
    clobbered: bool,
}

/// A terminal just reset: the default pen, no link.
impl Default for Rows {
    fn default() -> Self {
        Self { pen: Some(Pen::default()), link: None, open: false, wrap_fill: None, gap: None, placeholder: false, pen_null_tail: None, sgr: Vec::new(), dead: Vec::new(), ids: false, dead_ok: false, at_wrap: false, clobbered: false }
    }
}

/// In the cold history's text, a run of erased cells (see `Rows::cold_row`): this byte (never in
/// UTF-8), the kind, then the count (LEB128).
pub(crate) const GAP: u8 = 0xff;
/// Gap kinds: the default background (skipped over); the background of the pen just set
/// (erased); the same to the row's end, ending the line (EL).
const GAP_DEFAULT: u8 = 0;
const GAP_ERASE: u8 = 1;
const GAP_TO_END: u8 = 2;
/// A null cell that keeps the pen (and link) just set (no count): a print into a wide char's
/// second half leaves one, or a wide char that did not fit (see `Layout::pen_null`).
pub(crate) const GAP_PEN_NULL: u8 = 3;
/// The url id (the count) of the link the OSC 8 after it opens or closes: a link can die after
/// its line went cold (P13), and the cold text is written once.
pub(crate) const GAP_LINK: u8 = 4;

/// How a row written by [`Rows::row`] ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum End {
    /// The logical line continues on the next row: xterm.js wraps into it.
    Wraps,
    /// The logical line ends, and another row follows: the default pen, then CRLF.
    Breaks,
    /// The screen's last row: nothing follows.
    Last,
}

/// A cell xterm.js has content in (`hasContent`): printed, and not the placeholder a wide char
/// that did not fit leaves at a row's end.
fn printed(cell: &Cell) -> bool {
    cell.flags.contains(Flags::WRITTEN) && !cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
}

/// A null cell that keeps more of a pen than its background (or a link): what xterm.js leaves
/// where a wide char did not fit at a row's end, or where a print went into a wide char's second
/// half. Erasing gives a null cell only the background.
fn pen_null(cell: &Cell) -> bool {
    !printed(cell) && (Pen::of(cell) != Pen { bg: cell.bg, ..Pen::default() } || cell.extra.as_ref().is_some_and(|_| cell.hyperlink().is_some()))
}

/// The flags that take a cell off the cold writer's fast path: it is wide, a spacer, or a
/// zero-width char that joined nothing.
const SPECIAL: Flags = Flags::WIDE_CHAR.union(Flags::WIDE_CHAR_SPACER).union(Flags::LEADING_WIDE_CHAR_SPACER).union(Flags::ZERO_WIDTH);

/// Appends a printed cell's character (a tab stop moved over a written space leaves '\t' in it:
/// it is still a space).
#[inline(always)]
fn push_char(out: &mut Vec<u8>, c: char) {
    if c.is_ascii() {
        out.push(if c == '\t' { b' ' } else { c as u8 });
    } else {
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
}

/// A wide char's second half with no first half before it (ICH at a second half nulls the first,
/// and moves the second on: xterm.js's `insertCells`).
fn lone_second_half(cells: &[Cell], x: usize) -> bool {
    cells[x].flags.contains(Flags::WIDE_CHAR_SPACER) && (x == 0 || !cells[x - 1].flags.contains(Flags::WIDE_CHAR))
}

/// Not [`printed`], and the default pen and nothing else: as a reset terminal has the cell.
#[inline(always)]
fn blank(cell: &Cell) -> bool {
    !printed(cell)
        & matches!(cell.bg, Color::Named(NamedColor::Background))
        & matches!(cell.fg, Color::Named(NamedColor::Foreground))
        & (cell.flags & PEN_FLAGS).is_empty()
        & cell.extra.is_none()
}

/// The length of a row up to its last cell that is not [`blank`] (the cold
/// writer's hot path: most of a row is often blank). Every cell at or past the row's `occ` (P10)
/// equals its last cell: when that one is blank, so are they all, and the scan starts there.
#[inline]
fn used_len(row: &Row<Cell>) -> usize {
    let cells = &row[..];
    let mut end = cells.len();
    if end > 0 && blank(&cells[end - 1]) {
        end = end.min(row.occ());
    }
    while end >= 8 && cells[end - 8..end].iter().fold(true, |all, c| all & blank(c)) {
        end -= 8;
    }
    while end > 0 && blank(&cells[end - 1]) {
        end -= 1;
    }
    end
}

/// Writes the run of cells from `cells[x]` (a narrow printed one with nothing else) that have
/// its attributes and nothing else, up to `used`; returns where the run ends. A pen of named
/// colours (most of them) is compared without the general colour comparison.
#[inline(always)]
fn push_run(out: &mut Vec<u8>, cells: &[Cell], mut x: usize, used: usize) -> usize {
    let cell = &cells[x];
    let (flags, fg, bg) = (cell.flags, cell.fg, cell.bg);
    if let (Color::Named(f), Color::Named(b)) = (fg, bg) {
        for c in &cells[x..used] {
            if !(c.flags == flags && c.extra.is_none() && matches!(c.fg, Color::Named(n) if n == f) && matches!(c.bg, Color::Named(n) if n == b)) {
                break;
            }
            push_char(out, c.c);
            x += 1;
        }
    } else {
        for c in &cells[x..used] {
            if c.flags != flags || c.extra.is_some() || c.fg != fg || c.bg != bg {
                break;
            }
            push_char(out, c.c);
            x += 1;
        }
    }
    x
}

/// Prints a cell's character and its zero-width ones.
fn print_cell(out: &mut Vec<u8>, cell: &Cell) {
    // A tab stop moved over a written space leaves '\t' in it: it is still a space.
    let c = if cell.c == '\t' { ' ' } else { cell.c };
    if c.is_ascii() {
        out.push(c as u8);
    } else {
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
    for &z in cell.zerowidth().unwrap_or_default() {
        out.extend_from_slice(z.encode_utf8(&mut [0; 4]).as_bytes());
    }
}

impl Rows {
    /// The last row written continues on the next one.
    pub(crate) fn open(&self) -> bool {
        self.open
    }

    /// The next row continues a row not written here (one the cold history dropped).
    pub(crate) fn set_open(&mut self) {
        self.open = true;
    }

    pub(crate) fn set_pen(&mut self, out: &mut Vec<u8>, pen: Pen) {
        if Some(pen) != self.pen {
            // A line goes back and forth between a few pens: their SGR is kept, not formatted
            // again (the cold history writes every row that leaves the hot one).
            if let Some((_, sgr)) = self.sgr.iter().find(|(p, _)| *p == pen) {
                out.extend_from_slice(sgr);
            } else {
                let start = out.len();
                pen.write_sgr(out);
                if self.sgr.len() == 4 {
                    self.sgr.remove(0);
                }
                self.sgr.push((pen, out[start..].to_vec()));
            }
            self.pen = Some(pen);
        }
    }

    /// The link `cell` is written with: a link xterm.js has dropped (its cells keep the url id,
    /// drawn underlined, and nothing opens) is made dead again where it can be (`dead_link`), and
    /// written as none elsewhere: a link the application let die is not made live again.
    fn link(&self, cell: &Cell) -> Option<Hyperlink> {
        cell.hyperlink().filter(|l| self.dead.is_empty() || !self.is_dead(l) || (self.dead_ok && !self.at_wrap))
    }

    fn is_dead(&self, link: &Hyperlink) -> bool {
        self.dead.contains(&link.url_id())
    }

    /// Makes the pen's link a dead one (the review's construction): a link opened in the
    /// alternate buffer, which leaving it drops (P13), keeps its url id in the pen; the pen's SGR
    /// written again sets `HAS_EXTENDED` (DECRC of `?1049l` restored the bit saved without it).
    /// `?1049h` saves the cursor and `?1049l` puts it back where it was.
    fn dead_link(&mut self, out: &mut Vec<u8>) {
        out.extend_from_slice(b"\x1b[?1049h\x1b]8;;about:blank\x1b\\ \x1b[?1049l");
        self.clobbered = true;
        if let Some(pen) = self.pen {
            pen.write_sgr(out);
        }
    }

    /// Whether the second half without its first at `x` can be made (`Rows::row`): from the third
    /// column, after two cells that are printed narrow chars, or erased without a pen.
    fn ich_makes(&self, cells: &[Cell], x: usize) -> bool {
        x >= 2 && cells[x - 2..x].iter().all(|c| if printed(c) { !c.flags.intersects(SPECIAL) } else { !self.keeps_pen(c) && !c.flags.intersects(SPECIAL) })
    }

    /// [`pen_null`], a link xterm.js has dropped not counting (it is not written).
    fn keeps_pen(&self, cell: &Cell) -> bool {
        !printed(cell) && (Pen::of(cell) != Pen { bg: cell.bg, ..Pen::default() } || self.link(cell).is_some())
    }

    pub(crate) fn set_link(&mut self, out: &mut Vec<u8>, link: Option<Hyperlink>) {
        // Every dead link draws alike (no data): one made dead serves the cells of any.
        if let Some(l) = link.as_ref().filter(|l| !self.ids && self.is_dead(l)) {
            if !self.link.as_ref().is_some_and(|k| self.is_dead(k)) {
                self.dead_link(out);
            }
            self.link = Some(l.clone());
            return;
        }
        // Links that came without an id are told apart by their URI only: each OSC 8 an engine
        // reads makes a new id, so one rebuilt from a snapshot would differ there (G11).
        let same = match (&link, &self.link) {
            (Some(a), Some(b)) if a.id_is_generated() && b.id_is_generated() => a.uri() == b.uri(),
            (a, b) => a == b,
        };
        if !same {
            // The cold writer marks an OSC 8 that opens or closes a link with its url id.
            let id = match (&link, &self.link) {
                (Some(l), _) | (None, Some(l)) if self.ids => l.url_id(),
                _ => 0,
            };
            if id != 0 {
                out.extend_from_slice(&[GAP, GAP_LINK]);
                push_leb128(out, id as usize);
            }
            match &link {
                Some(l) => open_link(out, l),
                None => out.extend_from_slice(CLOSE_LINK),
            }
            self.link = link;
        }
    }

    /// The erase pen for cells of background `bg`: xterm.js's erase takes only the background.
    fn erase_pen(&self, bg: Color) -> Pen {
        Pen { bg, ..self.pen.unwrap_or_default() }
    }

    /// Whether `cell` is written with the pen set and no link (the common case, kept cheap: the
    /// cold history writes every row that leaves the hot one).
    #[inline]
    fn plain(&self, cell: &Cell) -> bool {
        cell.extra.is_none()
            && self.link.is_none()
            && self.pen.is_some_and(|p| p.fg == cell.fg && p.bg == cell.bg && p.flags == cell.flags & PEN_FLAGS && p.underline_color.is_none())
    }

    /// Writes one row's first `cols` cells from its first column, the cursor being there (an
    /// alternate screen's rows can be longer than the grid: xterm.js keeps their hidden tail).
    /// Printed cells are written with their pen; erased ones are skipped (CUF), or erased with
    /// their background (ECH, or EL where they run to the row's end) when it is not the default.
    /// How it ends: see [`End`].
    pub(crate) fn row(&mut self, out: &mut Vec<u8>, row: &Row<Cell>, cols: usize, end_of_row: End) {
        let continues = end_of_row == End::Wraps;
        let default_bg = Color::Named(NamedColor::Background);
        let cells = &row[..][..cols];
        out.reserve(cols + 16);
        let mut x = 0;
        // A row entered by a wrap at the screen's bottom is a new row that xterm.js fills with
        // the background of the pen that printed (its erase attribute): `fill`, which erased
        // cells of another background must then be erased from.
        let mut fill = default_bg;
        let entered = std::mem::take(&mut self.open);
        if entered {
            fill = self.wrap_fill.take().unwrap_or(cells[0].bg);
            if !printed(&cells[0]) || cells[0].flags.contains(Flags::ZERO_WIDTH) {
                // The row continues the one before, which left a wrap pending (or wrapped
                // already, below): wrap into the row with a printed space, then erase it again.
                self.set_link(out, None);
                let pen = self.erase_pen(cells[0].bg);
                self.set_pen(out, pen);
                out.extend_from_slice(b" \x1b[D\x1b[X");
            }
        }
        // A row that does not continue is written up to its last cell that is printed or has a
        // background: after it, every cell is as a reset terminal has it.
        // A null cell that keeps a pen (a wide char that wrapped left it in the last column) where
        // the row no longer continues: it is made the same way, and the next row's wrap undone
        // (EL from its first column). Not on the last row, where the wrap would scroll.
        let last_pen_null = end_of_row == End::Breaks && self.keeps_pen(&cells[cols - 1]);
        let mut used = if continues || last_pen_null || fill != default_bg {
            cols
        } else {
            cells.iter().rposition(|c| printed(c) || c.bg != default_bg || self.keeps_pen(c)).map_or(0, |i| i + 1)
        };
        if used > 0 && used < cols && self.keeps_pen(&cells[used - 1]) {
            used += 1; // the space written after it (below), erased again
        }
        if let Some(s) = (used..cols).rev().find(|&s| lone_second_half(cells, s)) {
            used = s + 1;
        }
        let mut broke = false;
        // The cell at `x` holds a space written there to make the one before it (see below).
        let mut dirty = false;
        self.at_wrap = entered && printed(&cells[0]) && !cells[0].flags.contains(Flags::ZERO_WIDTH);
        while x < used {
            if x > 0 {
                self.at_wrap = false;
            }
            let cell = &cells[x];
            if lone_second_half(cells, x) && self.ich_makes(cells, x) {
                // A wide char's second half without its first (ICH at it nulled the first and
                // moved it on): a wide char two cells back, ICH 1 at its second half, then the two
                // cells before this one written again.
                self.set_pen(out, Pen::of(cell));
                self.set_link(out, self.link(cell));
                csi_n(out, x - 1, b'G');
                out.extend_from_slice("\u{65e5}".as_bytes());
                self.set_link(out, None);
                self.set_pen(out, Pen::default());
                csi_n(out, x, b'G');
                out.extend_from_slice(b"\x1b[@");
                csi_n(out, x - 1, b'G');
                for c in &cells[x - 2..x] {
                    if printed(c) {
                        self.set_pen(out, Pen::of(c));
                        self.set_link(out, self.link(c));
                        print_cell(out, c);
                    } else if c.bg == default_bg {
                        out.extend_from_slice(b"\x1b[C");
                    } else {
                        self.set_link(out, None);
                        let pen = self.erase_pen(c.bg);
                        self.set_pen(out, pen);
                        out.extend_from_slice(b"\x1b[X\x1b[C");
                    }
                }
                out.extend_from_slice(b"\x1b[C");
                x += 1;
                dirty = false;
                continue;
            }
            if !printed(cell) && x + 1 < cols && self.keeps_pen(cell) {
                // A null cell that keeps a pen inside a row: xterm.js leaves one where a print
                // goes into a wide char's second half (and so does the engine, P7). A wide char
                // is printed here, then a space into its second half, which the next cell
                // replaces or erases again. CHA, not CUB: the wide char may end the row.
                self.set_pen(out, Pen::of(cell));
                self.set_link(out, self.link(cell));
                out.extend_from_slice("\u{65e5}".as_bytes());
                csi_n(out, x + 2, b'G');
                out.push(b' ');
                csi_n(out, x + 2, b'G');
                x += 1;
                dirty = true;
                continue;
            }
            if printed(cell) && cell.flags.contains(Flags::ZERO_WIDTH) {
                // A zero-width char that joined nothing (P7): xterm.js would join it to the cell
                // before, but a CSI in between resets its join state, as it did for the app.
                dirty = false;
                let pen = Pen::of(cell);
                pen.write_sgr(out);
                self.pen = Some(pen);
                self.set_link(out, self.link(cell));
                print_cell(out, cell);
                x += 1;
                continue;
            }
            if printed(cell) {
                dirty = false;
                if !self.plain(cell) {
                    self.set_pen(out, Pen::of(cell));
                    self.set_link(out, self.link(cell));
                }
                print_cell(out, cell);
                x += if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
                if cell.extra.is_none() && !cell.flags.contains(Flags::WIDE_CHAR) {
                    // The cells after it with the same attributes and nothing else (most of them).
                    let (fg, bg, flags) = (cell.fg, cell.bg, cell.flags);
                    for c in &cells[x..used] {
                        if c.flags != flags || c.fg != fg || c.bg != bg || c.extra.is_some() {
                            break;
                        }
                        match c.c {
                            '\t' => out.push(b' '),
                            ch if ch.is_ascii() => out.push(ch as u8),
                            ch => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
                        }
                        x += 1;
                    }
                }
                continue;
            }
            // A run of erased cells with one background.
            let bg = cell.bg;
            let mut end = x + 1;
            while end < used && !printed(&cells[end]) && cells[end].bg == bg && !(end + 1 < cols && self.keeps_pen(&cells[end])) && !lone_second_half(cells, end) {
                end += 1;
            }
            let to_end = end == cols && !continues && !last_pen_null;
            if bg != fill || bg != default_bg || std::mem::take(&mut dirty) {
                self.set_link(out, None);
                let pen = self.erase_pen(bg);
                self.set_pen(out, pen);
                // Not EL from the first column of a wrapped row: that also clears the wrap.
                if to_end && !(entered && x == 0) {
                    out.extend_from_slice(b"\x1b[K");
                } else {
                    csi_n(out, end - x, b'X');
                }
            }
            if to_end {
                break;
            }
            if end == cols {
                // The row continues, but its last cell is erased: no print reaches xterm.js's
                // pending wrap without filling that cell. A wide char printed in the last column
                // does not fit: xterm.js wraps, leaving there a null cell with the pen (alacritty
                // leaves its placeholder, which is written the same way). Then it is erased again.
                if end - 1 > x {
                    csi_n(out, end - 1 - x, b'C');
                }
                let last = &row[Column(cols - 1)];
                self.set_pen(out, Pen::of(last));
                self.set_link(out, self.link(last));
                out.extend_from_slice("\u{65e5}\r".as_bytes());
                self.set_link(out, None);
                self.set_pen(out, Pen::default());
                if continues {
                    out.extend_from_slice(b"\x1b[2X");
                    self.wrap_fill = Some(last.bg);
                } else {
                    // EL from the first column also clears the wrap (xterm.js's `isWrapped`):
                    // the line break is done.
                    out.extend_from_slice(b"\x1b[K");
                    broke = true;
                }
            } else {
                csi_n(out, end - x, b'C');
            }
            x = end;
        }
        self.at_wrap = false;
        self.set_link(out, None);
        self.open = continues;
        if end_of_row == End::Breaks && !broke {
            self.end_line(out);
        }
    }

    /// Ends a logical line: the default pen, then CRLF.
    pub(crate) fn end_line(&mut self, out: &mut Vec<u8>) {
        self.set_link(out, None);
        self.set_pen(out, Pen::default());
        out.extend_from_slice(b"\r\n");
    }

    /// The pen and link the next row starts with (the cold history keeps them for each row of a
    /// line still open, to start it there once the rows before it are dropped).
    pub(crate) fn state(&self) -> (Option<Pen>, Option<Hyperlink>) {
        (self.pen, self.link.clone())
    }

    /// Writes the row of the cold history (all `row.len()` cells) in a form that does not depend
    /// on the width it had: printed cells as [`Rows::row`] writes them, with their pen and link
    /// (which carry on across the rows of a line); a run of erased cells as a [`GAP`], merged
    /// across rows, which [`render_cold`] turns into moves and erases at the width it is drawn
    /// at, as xterm.js's reflow would have laid it out; no wrap tricks (a wide char that did
    /// not fit leaves a placeholder, which is not a cell of the line: drawn, it wraps again where
    /// it does not fit). A null cell keeps only its background. With `continues`, the line goes
    /// on in the next row; else it ends (default pen, CRLF).
    pub(crate) fn cold_row(&mut self, out: &mut Vec<u8>, row: &Row<Cell>, continues: bool) {
        let cells = &row[..];
        let cols = cells.len();
        // A null cell ending the row before, where this one starts with a wide char, is the
        // placeholder of a wide char that did not fit (as xterm.js's reflow leaves it, a plain
        // null cell), not a cell of the line.
        if std::mem::take(&mut self.placeholder) && cells[0].flags.contains(Flags::WIDE_CHAR) {
            match &mut self.gap {
                Some((1, _)) => self.gap = None,
                Some((n, _)) => *n -= 1,
                None => {}
            }
        }
        // Likewise a null cell that keeps a pen; else it is a cell of the line.
        if let Some((pen, link)) = self.pen_null_tail.take()
            && !cells[0].flags.contains(Flags::WIDE_CHAR)
        {
            self.flush_gap(out);
            self.pen_null(out, pen, link);
        }
        // A line that ends here ends at its last cell that is not blank: the default cells after
        // it are as a reset terminal has them.
        let default_bg = Color::Named(NamedColor::Background);
        let used = if continues { cols } else { used_len(row) };
        out.reserve(used + 32);
        let mut x = 0;
        while x < used {
            let cell = &cells[x];
            let flags = cell.flags;
            if cell.extra.is_none() && flags & (Flags::WRITTEN | SPECIAL) == Flags::WRITTEN {
                // A run of narrow printed cells with one pen and nothing else (most of them).
                if self.gap.is_some() {
                    self.flush_gap(out);
                }
                if !self.plain(cell) {
                    self.set_pen(out, Pen::of(cell));
                    self.set_link(out, None);
                }
                x = push_run(out, cells, x, used);
                continue;
            }
            if printed(cell) {
                self.flush_gap(out);
                if cell.flags.contains(Flags::ZERO_WIDTH) {
                    // As in `row`: a CSI keeps it from joining the cell before.
                    let pen = Pen::of(cell);
                    pen.write_sgr(out);
                    self.pen = Some(pen);
                    self.set_link(out, self.link(cell));
                    print_cell(out, cell);
                    x += 1;
                    continue;
                }
                if !self.plain(cell) {
                    self.set_pen(out, Pen::of(cell));
                    self.set_link(out, self.link(cell));
                }
                print_cell(out, cell);
                x += if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
                if cell.extra.is_none() && !cell.flags.contains(Flags::WIDE_CHAR) {
                    // The cells after it with the same attributes and nothing else (most).
                    let (fg, bg, flags) = (cell.fg, cell.bg, cell.flags);
                    for c in &cells[x..used] {
                        if c.flags != flags || c.fg != fg || c.bg != bg || c.extra.is_some() {
                            break;
                        }
                        match c.c {
                            '\t' => out.push(b' '),
                            ch if ch.is_ascii() => out.push(ch as u8),
                            ch => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
                        }
                        x += 1;
                    }
                }
                continue;
            }
            if pen_null(cell) {
                // A null cell that keeps a pen (a print into a wide char's second half left it, or
                // a wide char that did not fit): written as such, not as erased cells.
                if continues && x == cols - 1 {
                    self.pen_null_tail = Some((Pen::of(cell), cell.hyperlink()));
                } else {
                    self.flush_gap(out);
                    self.pen_null(out, Pen::of(cell), cell.hyperlink());
                }
                x += 1;
                continue;
            }
            match &mut self.gap {
                Some((n, bg)) if *bg == cell.bg => *n += 1,
                _ => {
                    self.flush_gap(out);
                    self.gap = Some((1, cell.bg));
                }
            }
            x += 1;
        }
        self.placeholder = continues && x == cols && !printed(&cells[cols - 1]) && !pen_null(&cells[cols - 1]) && !cells[cols - 1].flags.contains(Flags::WIDE_CHAR_SPACER);
        if !continues {
            // Trailing erased cells with a background: those reaching the row's end run to it (EL).
            match self.gap.take() {
                Some((_, bg)) if bg == default_bg => {}
                Some((_, bg)) if used == cols => {
                    self.set_link(out, None);
                    self.set_pen(out, Pen { bg, ..Pen::default() });
                    out.extend_from_slice(&[GAP, GAP_TO_END, 0]);
                }
                gap => {
                    self.gap = gap;
                    self.flush_gap(out);
                }
            }
            self.end_line(out);
        }
        self.open = continues;
    }

    /// A [`GAP_PEN_NULL`] with its pen and link.
    fn pen_null(&mut self, out: &mut Vec<u8>, pen: Pen, link: Option<Hyperlink>) {
        self.set_pen(out, pen);
        self.set_link(out, link);
        out.extend_from_slice(&[GAP, GAP_PEN_NULL]);
    }

    /// Writes the null cell that keeps a pen the last row ended with, if any (the line goes on in
    /// the hot part: it is a cell of the line there too).
    pub(crate) fn flush_pen_null(&mut self, out: &mut Vec<u8>) {
        if let Some((pen, link)) = self.pen_null_tail.take() {
            self.pen_null(out, pen, link);
        }
    }

    /// Writes the pending run of erased cells, if any.
    pub(crate) fn flush_gap(&mut self, out: &mut Vec<u8>) {
        let Some((n, bg)) = self.gap.take() else { return };
        let kind = if bg == Color::Named(NamedColor::Background) {
            GAP_DEFAULT
        } else {
            self.set_link(out, None);
            self.set_pen(out, Pen { bg, ..Pen::default() });
            GAP_ERASE
        };
        out.extend_from_slice(&[GAP, kind]);
        push_leb128(out, n);
    }

    /// Writes rows of the cold history from here on (links marked with their url ids), or not.
    pub(crate) fn set_ids(&mut self, on: bool) {
        self.ids = on;
    }

}

/// Appends `n` as LEB128 (a [`GAP`]'s count).
fn push_leb128(out: &mut Vec<u8>, mut n: usize) {
    loop {
        let low = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(low);
            return;
        }
        out.push(low | 0x80);
    }
}

/// What [`render_cold`] tracks through the cold text: the column xterm.js's autowrap reaches,
/// and the last SGR and OSC 8 written (to restore them after a wrap it makes).
struct Layout<'a> {
    cols: usize,
    x: usize,
    /// A zero-width char printed now joins the cell before (no sequence since it).
    joinable: bool,
    pen: &'a [u8],
    link: Option<&'a [u8]>,
    /// The row reached was entered by a wrap with a background set: at the screen's bottom,
    /// xterm.js fills the row it scrolls in with it (its erase attribute), where the line's own
    /// cells may be the default.
    filled: bool,
    /// The rows the line wrapped into so far (for [`line_rows`]).
    wraps: usize,
}

/// Whether the SGR `sgr` (`CSI 0;... m`, as `Pen::write_sgr` writes it) sets a background.
fn sets_background(sgr: &[u8]) -> bool {
    let params = &sgr[2.min(sgr.len())..sgr.len().saturating_sub(1)];
    params.split(|&b| b == b';').any(|p| matches!(p, [b'4', b'0'..=b'8'] | [b'1', b'0', b'0'..=b'7']))
}

impl<'a> Layout<'a> {
    /// Moves over `cells` cells as xterm.js prints: past the row's end, it wraps first.
    fn print(&mut self, cells: usize) {
        if self.x + cells > self.cols {
            self.filled = sets_background(self.pen);
            self.x = cells;
            self.wraps += 1;
        } else {
            self.x += cells;
        }
    }

    /// Follows `text` (no gap in it): prints, SGR, OSC 8, CR.
    fn follow(&mut self, text: &'a [u8]) {
        let mut i = 0;
        while i < text.len() {
            let b = text[i];
            if b == 0x1b {
                let end = sequence_end(text, i);
                let seq = &text[i..end];
                if seq.len() > 2 && seq[1] == b'[' && seq[seq.len() - 1] == b'm' {
                    self.pen = seq;
                } else if seq.starts_with(b"\x1b]8;") {
                    self.link = (!seq.starts_with(CLOSE_LINK)).then_some(seq);
                }
                self.joinable = false;
                i = end;
                continue;
            }
            match b {
                b'\r' => {
                    self.x = 0;
                    i += 1;
                    continue;
                }
                b'\n' => {
                    i += 1;
                    continue;
                }
                _ => {}
            }
            let len = utf8_len(b);
            let c = std::str::from_utf8(&text[i..(i + len).min(text.len())]).ok().and_then(|s| s.chars().next()).unwrap_or(' ');
            match super::width::char_width(c).unwrap_or(0) {
                0 if self.joinable => {}
                0 => self.print(1),
                w => self.print(w),
            }
            self.joinable = true;
            i += len;
        }
    }

    /// Writes a run of `n` erased cells (`kind`) from the column reached: CUF over default ones,
    /// ECH (with the pen just set) for others, EL for a run to the line's end. Where the run
    /// reaches the row's end and more of the line follows (`more`), the row must wrap with its
    /// last cell erased: a wide char that does not fit wraps it (as `Rows::row` does).
    fn gap(&mut self, out: &mut Vec<u8>, kind: u8, mut n: usize, more: bool) {
        if kind == GAP_TO_END {
            if self.x == 0 {
                // EL from the first column would also clear a wrap.
                csi_n(out, self.cols, b'X');
            } else {
                out.extend_from_slice(b"\x1b[K");
            }
            return;
        }
        let default = kind == GAP_DEFAULT;
        while n > 0 {
            if self.x >= self.cols {
                // A wrap pending: into the next row with a space, erased again below (with the
                // default background, for a default run).
                if default {
                    out.extend_from_slice(b"\x1b[0m");
                }
                out.extend_from_slice(b" \x1b[D\x1b[X");
                if default {
                    self.restore_pen(out);
                }
                self.x = 0;
                self.wraps += 1;
                self.filled = !default && sets_background(self.pen);
            }
            let k = n.min(self.cols - self.x);
            n -= k;
            if !default {
                csi_n(out, k, b'X');
            } else if self.filled {
                out.extend_from_slice(b"\x1b[0m");
                csi_n(out, k, b'X');
                self.restore_pen(out);
            }
            if self.x + k == self.cols && (n > 0 || more) {
                if k > 1 {
                    csi_n(out, k - 1, b'C');
                }
                if default {
                    out.extend_from_slice(b"\x1b[0m");
                }
                if self.link.is_some() {
                    out.extend_from_slice(CLOSE_LINK);
                }
                out.extend_from_slice("\u{65e5}\r\x1b[0m\x1b[2X".as_bytes());
                self.restore_pen(out);
                if let Some(link) = self.link {
                    out.extend_from_slice(link);
                }
                self.x = 0;
                self.wraps += 1;
                self.filled = !default && sets_background(self.pen);
            } else if n > 0 || more {
                csi_n(out, k, b'C');
                self.x += k;
            }
        }
        self.joinable = false;
    }

    /// Writes a null cell that keeps the pen and link set, at the column reached (as `Rows::row`
    /// makes one): a wide char printed there, a space into its second half (CHA: the wide char
    /// may end the row), which is erased again with the default pen. In the last column the wide
    /// char does not fit and wraps, leaving the cell so; it is erased on the next row, where the
    /// line goes on (`more`), or else that row's wrap is undone (EL from its first column): where
    /// the cell ends the line (`last`), that is its line break (on a screen of one row, the row is
    /// gone into the history once the wide char wraps); else the cursor goes back up, for the line
    /// break that follows. Returns whether the line break is made.
    fn pen_null(&mut self, out: &mut Vec<u8>, more: bool, last: bool) -> bool {
        out.extend_from_slice("\u{65e5}".as_bytes());
        if self.x + 1 >= self.cols {
            // The wide char wraps: the row it enters is filled with the pen's background.
            self.filled = sets_background(self.pen);
        }
        if self.x + 1 == self.cols {
            out.extend_from_slice(b"\r\x1b[0m");
            if !more && last {
                out.extend_from_slice(b"\x1b[K");
                self.restore_pen(out);
                (self.x, self.filled, self.joinable) = (0, false, false);
                return true;
            }
            out.extend_from_slice(if more { b"\x1b[2X" } else { b"\x1b[K\x1b[A" });
            self.restore_pen(out);
            if more {
                self.x = 0;
                self.wraps += 1;
            } else {
                // Back on the row the cell ends, which the line ends with.
                (self.x, self.filled) = (self.cols, false);
            }
        } else {
            let at = if self.x >= self.cols { 0 } else { self.x };
            self.wraps += usize::from(self.x >= self.cols);
            csi_n(out, at + 2, b'G');
            out.push(b' ');
            csi_n(out, at + 2, b'G');
            out.extend_from_slice(b"\x1b[0m\x1b[X");
            self.restore_pen(out);
            self.x = at + 1;
        }
        self.joinable = false;
        false
    }

    fn restore_pen(&self, out: &mut Vec<u8>) {
        if self.pen != b"\x1b[0m" {
            out.extend_from_slice(self.pen);
        }
    }
}

/// The end of the escape sequence at `text[at]` (CSI, or OSC up to ST or BEL).
fn sequence_end(text: &[u8], at: usize) -> usize {
    match text.get(at + 1) {
        Some(b'[') => text[at + 2..].iter().position(|b| (0x40..=0x7e).contains(b)).map_or(text.len(), |p| at + 3 + p),
        Some(b']') => {
            let mut i = at + 2;
            while i < text.len() {
                if text[i] == 0x07 {
                    return i + 1;
                }
                if text[i] == 0x1b && text.get(i + 1) == Some(&b'\\') {
                    return i + 2;
                }
                i += 1;
            }
            text.len()
        }
        _ => (at + 2).min(text.len()),
    }
}

fn utf8_len(lead: u8) -> usize {
    match lead {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}

/// Reads the count of a [`GAP`] at `text[at..]`: (count, bytes read).
pub(crate) fn gap_count(text: &[u8], at: usize) -> (usize, usize) {
    let (mut n, mut shift, mut i) = (0usize, 0, at);
    while let Some(&b) = text.get(i) {
        n |= usize::from(b & 0x7f) << shift;
        shift += 7;
        i += 1;
        if b & 0x80 == 0 {
            break;
        }
    }
    (n, i - at)
}

/// Whether anything is printed in `text` before its line ends (CR); `open`: the text ends a line
/// that goes on (in the hot history).
fn prints_before_line_end(text: &[u8], open: bool) -> bool {
    let mut i = 0;
    while i < text.len() {
        match text[i] {
            0x1b => i = sequence_end(text, i),
            // A null cell that keeps a pen takes a cell, as a print does; erased cells with a
            // background to the row's end start where the run before them ends.
            GAP if matches!(text.get(i + 1), Some(&GAP_PEN_NULL | &GAP_TO_END)) => return true,
            GAP => i += 2 + gap_count(text, i + 2).1,
            b'\r' => return false,
            _ => return true,
        }
    }
    open
}

/// Appends the cold history's text (`Rows::cold_row`) drawn at `cols` columns from the start of
/// a row: lines without a [`GAP`] as they are (xterm.js's autowrap lays them out as its reflow
/// would), the others with their runs of erased cells laid out at this width. `open`: the last
/// line goes on in the hot history. `alive`: whether xterm.js still has the link of a url id
/// (`Term::link_alive`); a dead one is not opened.
pub(crate) fn render_cold(out: &mut Vec<u8>, text: &[u8], cols: usize, open: bool, alive: &dyn Fn(u32) -> bool) {
    let mut at = 0;
    while at < text.len() {
        // The line's end: its LF, past the gaps in it (a gap's count can hold an LF byte).
        let (mut end, mut gaps) = (text.len(), false);
        let mut i = at;
        while let Some(p) = memchr::memchr2(b'\n', GAP, &text[i.min(text.len())..]).map(|p| i + p) {
            if text[p] == b'\n' {
                end = p + 1;
                break;
            }
            gaps = true;
            i = p + 2 + if text.get(p + 1) == Some(&GAP_PEN_NULL) { 0 } else { gap_count(text, p + 2).1 };
        }
        let line = &text[at..end];
        // As it is, unless it holds a gap or may wrap with a background set (each cell takes a
        // byte at least).
        if !gaps && !(line.len() > cols && memchr::memmem::find_iter(line, b"\x1b[").any(|i| sets_background(&line[i..sequence_end(line, i)]))) {
            out.extend_from_slice(line);
        } else {
            render_line(out, line, cols, open && end == text.len(), alive);
        }
        at = end;
    }
}

/// One line of [`render_cold`], laid out at `cols`; `open`: it goes on in the hot history.
/// Returns the rows the line takes.
fn render_line(out: &mut Vec<u8>, line: &[u8], cols: usize, open: bool, alive: &dyn Fn(u32) -> bool) -> usize {
    let body = line.strip_suffix(b"\r\n").unwrap_or(line);
    let mut layout = Layout { cols, x: 0, joinable: false, pen: b"\x1b[0m", link: None, filled: false, wraps: 0 };
    let mut at = 0;
    let mut to_end = false;
    // The line break is made already (`Layout::pen_null`).
    let mut broke = false;
    while at < body.len() {
        let Some(next) = memchr::memchr(GAP, &body[at..]).map(|p| at + p) else {
            layout.follow(&body[at..]);
            out.extend_from_slice(&body[at..]);
            break;
        };
        layout.follow(&body[at..next]);
        out.extend_from_slice(&body[at..next]);
        let kind = body[next + 1];
        let (n, len) = if kind == GAP_PEN_NULL { (1, 0) } else { gap_count(body, next + 2) };
        at = next + 2 + len;
        if kind == GAP_LINK {
            if !alive(n as u32) {
                // The OSC 8 after it is not written: the link's cells go without one (closing
                // the link open before it), and its close has nothing to close.
                let end = sequence_end(body, at);
                if !body[at..end].starts_with(CLOSE_LINK) && layout.link.take().is_some() {
                    out.extend_from_slice(CLOSE_LINK);
                }
                at = end;
                layout.joinable = false;
            }
            continue;
        }
        let more = prints_before_line_end(&body[at..], open);
        to_end = kind == GAP_TO_END;
        if kind == GAP_PEN_NULL {
            // Nothing but sequences after it: no cell, no gap but a link's mark.
            let last = body[at..].split(|&b| b == GAP).skip(1).all(|after| after.first() == Some(&GAP_LINK));
            broke = layout.pen_null(out, more, last && !line[body.len()..].is_empty());
        } else {
            layout.gap(out, kind, n, more);
        }
    }
    // The rest of a row a wrap filled with a background is the default in the line (the pen is the
    // default by now: the line ended with it).
    if layout.filled && !to_end && !open && layout.x < cols {
        out.extend_from_slice(b"\x1b[K");
    }
    if !broke {
        out.extend_from_slice(&line[body.len()..]);
    }
    layout.wraps + 1
}

/// The rows a line of the cold text (one `Rows::cold_row` wrote, to its line break) takes drawn at
/// `cols` columns: the line laid out as [`render_cold`] lays it out (xterm.js's autowrap). A line
/// of narrow chars, runs of erased cells and sequences only (most) is counted without that.
pub(crate) fn line_rows(line: &[u8], cols: usize) -> usize {
    match line_cells(line) {
        Some(cells) => cells.div_ceil(cols).max(1),
        None => render_line(&mut Vec::new(), line, cols, false, &|_| true),
    }
}

/// The cells a line of the cold text spans unwrapped, if it holds nothing but narrow chars, runs
/// of erased cells and sequences (`None`: a wide or zero-width char, or a null cell that keeps a
/// pen, which wrap by their own rules).
pub(crate) fn line_cells(line: &[u8]) -> Option<usize> {
    // Most lines: printable ASCII and a line break only (the cold push's hot path, the review's I9).
    if line.is_ascii() && memchr::memchr(0x1b, line).is_none() {
        return Some(line.len() - line.iter().rev().take(2).filter(|&&b| b == b'\r' || b == b'\n').count());
    }
    let (mut i, mut cells) = (0, 0);
    while i < line.len() {
        match line[i] {
            0x1b => i = sequence_end(line, i),
            GAP => {
                let kind = *line.get(i + 1)?;
                if kind == GAP_PEN_NULL {
                    return None;
                }
                let (n, len) = gap_count(line, i + 2);
                if kind == GAP_DEFAULT || kind == GAP_ERASE {
                    cells += n;
                }
                i += 2 + len;
            }
            b'\r' | b'\n' => i += 1,
            0x20..0x7f => {
                cells += 1;
                i += 1;
            }
            lead => {
                let len = utf8_len(lead);
                let c = std::str::from_utf8(line.get(i..i + len)?).ok()?.chars().next()?;
                if super::width::char_width(c) != Some(1) {
                    return None;
                }
                cells += 1;
                i += len;
            }
        }
    }
    Some(cells)
}

/// From the first column of a terminal's first row, just reset: makes it a row xterm.js marks
/// wrapped, continuing one that is not there (as xterm.js's buffer starts once its scrollback
/// dropped the start of a line, or `CSI S` or DL removed it). A row of `cols` spaces is printed,
/// one more space wraps into the next row (which xterm.js and the engine mark wrapped), and DL
/// removes the first, leaving the cursor at the start of the wrapped row. Its first cell holds
/// a space, which the row written next replaces. On a screen of one row the first row scrolls
/// off instead: gone in the alternate buffer (no DL then), and kept in the main one's scrollback,
/// which ED 3 then clears (nothing else is in it: the row starts the buffer).
pub(crate) fn start_wrapped(out: &mut Vec<u8>, cols: usize, rows: usize, alternate: bool) {
    out.resize(out.len() + cols + 1, b' ');
    out.extend_from_slice(match (rows, alternate) {
        (1, true) => b"\r",
        (1, false) => b"\x1b[3J\r",
        _ => b"\x1b[H\x1b[M",
    });
}

fn cup(out: &mut Vec<u8>, line: usize, column: usize) {
    let _ = write!(out, "\x1b[{};{}H", line + 1, column + 1);
}

/// `ESC ( x` / `ESC ) x` for G0 and G1 where any set differs from ASCII, `ESC * x` / `ESC + x`
/// for G2 and G3 where they do (the review's I6: xterm.js keeps them, and DECSC triggers on
/// them), and SO when G1 is the active set. Returns whether it wrote anything; [`reset_charsets`]
/// undoes it.
fn charsets(out: &mut Vec<u8>, sets: &Charsets, active: CharsetIndex) -> bool {
    let code = StandardCharset::designation;
    let ascii = StandardCharset::Ascii;
    if *sets == Charsets::default() && active == CharsetIndex::G0 {
        return false;
    }
    out.extend_from_slice(&[0x1b, b'(', code(sets[CharsetIndex::G0]), 0x1b, b')', code(sets[CharsetIndex::G1])]);
    for (index, intermediate) in [(CharsetIndex::G2, b'*'), (CharsetIndex::G3, b'+')] {
        if sets[index] != ascii {
            out.extend_from_slice(&[0x1b, intermediate, code(sets[index])]);
        }
    }
    if active == CharsetIndex::G1 {
        out.push(0x0e); // SO
    }
    true
}

/// Back to the sets of a terminal just reset, after [`charsets`] wrote `sets`.
fn reset_charsets(out: &mut Vec<u8>, sets: &Charsets) {
    out.extend_from_slice(b"\x1b(B\x1b)B");
    for (index, reset) in [(CharsetIndex::G2, b"\x1b*B"), (CharsetIndex::G3, b"\x1b+B")] {
        if sets[index] != StandardCharset::Ascii {
            out.extend_from_slice(reset);
        }
    }
    out.push(0x0f); // SI
}

/// Puts the cursor at a pending wrap after `column` of `row` (screen line `line`): the last
/// column, or a wide char's second half there. It prints that cell again, with its pen, so the
/// next print wraps (xterm.js's `x == cols`). A cell that holds nothing is printed as a space:
/// its column and background are returned, for the caller to erase it again once the position
/// has been used. A column past the screen's last (a hidden alternate buffer keeps its saved one
/// across a resize) is the last: DECRC clamps it there (xterm.js's `_restrictCursor`).
fn reach_pending_wrap(out: &mut Vec<u8>, rows: &mut Rows, row: &Row<Cell>, line: usize, column: Column, cols: usize) -> Option<(usize, Color)> {
    let at = pending_wrap_cell(row, column, cols);
    cup(out, line, at.0);
    let cell = &row[at];
    if printed(cell) {
        rows.set_pen(out, Pen::of(cell));
        rows.set_link(out, rows.link(cell));
        print_cell(out, cell);
        None
    } else {
        rows.set_link(out, None);
        out.push(b' ');
        Some((at.0, cell.bg))
    }
}

/// Whether the screen's last row ends with a null cell that keeps a pen [`grid_rows`] can make:
/// the wide char that leaves it does not fit, and on the last row its wrap scrolls. So the screen
/// is written a row short (its first row left out), the last row's wrap scrolls it onto its place,
/// RI from the top drops the junk row the wrap made and brings the screen down, and the first row
/// is written last. Not where a row continues another across that seam, nor where the first row
/// ends with such a cell itself (its own trick would erase the row after it); `keeps_pen`: the
/// writer's test, or [`pen_null`] for [`unwritable`].
fn last_cell_by_ri(grid: &Grid<Cell>, keeps_pen: impl Fn(&Cell) -> bool) -> bool {
    let (cols, screen) = (grid.columns(), grid.screen_lines());
    let last = &grid[Line(screen as i32 - 1)][Column(cols - 1)];
    screen >= 2
        && keeps_pen(last)
        && !last.flags.contains(Flags::WIDE_CHAR_SPACER)
        && !grid[Line(0)].wrapped()
        && !grid[Line(1)].wrapped()
        && !keeps_pen(&grid[Line(0)][Column(cols - 1)])
}

/// Every row of `grid`, its history first: CRLF between logical lines, none after the last row.
fn grid_rows(rows: &mut Rows, grid: &Grid<Cell>, out: &mut Vec<u8>) {
    let cols = grid.columns();
    let bottom = grid.screen_lines() as i32 - 1;
    let by_ri = last_cell_by_ri(grid, |c| rows.keeps_pen(c));
    for line in -(grid.history_size() as i32)..=bottom {
        if by_ri && line == 0 {
            continue;
        }
        // xterm.js's `isWrapped` (P7): the next row continues this one.
        let continues = line < bottom && grid[Line(line + 1)].wrapped();
        let end = if continues {
            End::Wraps
        } else if line < bottom || by_ri {
            End::Breaks
        } else {
            End::Last
        };
        rows.row(out, &grid[Line(line)], cols, end);
    }
    if by_ri {
        out.extend_from_slice(b"\x1b[H\x1bM");
        rows.row(out, &grid[Line(0)], cols, End::Breaks);
    } else if pen_null_by_run_end(grid, |c| rows.keeps_pen(c)) {
        // The review's construction: a wide char printed in the last two columns, then a narrow
        // char over its first half with the cell's pen; xterm.js's print-run end makes the second
        // half a null cell with the pen in use. Then the cell before it is written again.
        let (line, last) = (bottom as usize, &grid[Line(bottom)][Column(cols - 1)]);
        let before = &grid[Line(bottom)][Column(cols - 2)];
        cup(out, line, cols - 2);
        rows.set_pen(out, Pen::of(last));
        rows.set_link(out, rows.link(last));
        out.extend_from_slice("\u{65e5}".as_bytes());
        cup(out, line, cols - 2);
        out.push(b'x');
        cup(out, line, cols - 2);
        if printed(before) {
            rows.set_pen(out, Pen::of(before));
            rows.set_link(out, rows.link(before));
            print_cell(out, before);
        } else {
            rows.set_link(out, None);
            let pen = rows.erase_pen(before.bg);
            rows.set_pen(out, pen);
            out.extend_from_slice(b"\x1b[X");
        }
    }
}

/// The screen's last cell is a null cell that keeps a pen [`grid_rows`] makes by xterm.js's
/// print-run end: not after a wide char's second half (written again, the cell before would take
/// both columns).
fn pen_null_by_run_end(grid: &Grid<Cell>, keeps_pen: impl Fn(&Cell) -> bool) -> bool {
    let (cols, bottom) = (grid.columns(), grid.screen_lines() as i32 - 1);
    let (last, before) = (&grid[Line(bottom)][Column(cols - 1)], &grid[Line(bottom)][Column(cols - 2)]);
    !last_cell_by_ri(grid, &keeps_pen) && keeps_pen(last) && !last.flags.contains(Flags::WIDE_CHAR_SPACER) && !before.flags.intersects(SPECIAL)
}

/// The url ids of the links xterm.js has dropped (P13) that cells of the main or the active grid
/// still hold.
fn dead_links(term: &Term<Silent>) -> Vec<u32> {
    let mut dead = Vec::new();
    let grids: &[&Grid<Cell>] = if term.mode().contains(TermMode::ALT_SCREEN) { &[term.main_grid(), term.grid()] } else { &[term.grid()] };
    for grid in grids {
        for y in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
            for cell in &grid[Line(y)][..] {
                let id = cell.url_id();
                if id != 0 && !dead.contains(&id) && cell.hyperlink().is_some_and(|l| !term.link_alive(&l)) {
                    dead.push(id);
                }
            }
        }
    }
    dead
}

/// DECSC of `saved`, the cursor being where it goes: its character set and pen first.
/// `extended` (`saved_extended`: xterm.js's `BgFlags.HAS_EXTENDED` in the saved pen, which DECRC
/// restores, so that the `extended` in use then shows or not). `mapping`: the character mapping
/// xterm.js's DECSC saved (`savedCharset`), which DECRC restores.
/// `dead_pen`: saved by `?1049h` instead, which saves as DECSC does, and in the alternate buffer a
/// link is opened that leaving it drops: the pen keeps its url id, dead (as `Rows::dead_link`).
fn save_cursor(out: &mut Vec<u8>, rows: &mut Rows, saved: &alacritty_terminal::grid::Cursor<Cell>, active: CharsetIndex, saved_extended: bool, mapping: StandardCharset) {
    save_cursor_with(out, rows, saved, active, saved_extended, mapping, false);
}

fn save_cursor_with(out: &mut Vec<u8>, rows: &mut Rows, saved: &alacritty_terminal::grid::Cursor<Cell>, active: CharsetIndex, saved_extended: bool, mapping: StandardCharset, dead_pen: bool) {
    // xterm.js saves the mapping in use only: the active set is designated as it, for DECSC.
    let mut sets = saved.charsets;
    sets[active] = mapping;
    let designated = charsets(out, &sets, active);
    rows.set_pen(out, Pen::of(&saved.template));
    // An underline sets it (its style is in `extended`); without one, only a link does.
    // A link open (one a pending wrap was reached with) would set it: closed (OSC 8 updates it).
    let link = saved_extended && !saved.template.flags.intersects(Flags::ALL_UNDERLINES);
    rows.set_link(out, None);
    if link {
        out.extend_from_slice(SAVED_EXTENDED_LINK);
    }
    if dead_pen {
        out.extend_from_slice(b"\x1b[?1049h\x1b]8;;about:blank\x1b\\ \x1b[?1049l");
    } else {
        out.extend_from_slice(b"\x1b7");
        if link {
            out.extend_from_slice(CLOSE_LINK);
        }
    }
    if designated {
        reset_charsets(out, &sets);
    }
}

/// The mapping the active buffer's DECSC saved (P11).
fn saved_mapping(term: &Term<Silent>) -> StandardCharset {
    term.xterm_charsets().1[usize::from(term.mode().contains(TermMode::ALT_SCREEN))]
}

/// The link open while DECSC saves a pen with `HAS_EXTENDED` and no underline: no cell is printed
/// with it.
const SAVED_EXTENDED_LINK: &[u8] = b"\x1b]8;;about:blank\x1b\\";

/// xterm.js's `HAS_EXTENDED` in the active buffer's saved pen (P15).
fn saved_extended(term: &Term<Silent>) -> bool {
    term.xterm_pen().1[usize::from(term.mode().contains(TermMode::ALT_SCREEN))].1
}

/// Where [`save_ahead`] saves the cursor, if it does: the line feeds of scaffolding under it and
/// the row it is saved on. It does for a saved cursor below the main screen (the rows shrank after
/// DECSC, or ED 3 moved it: xterm.js's `savedY` is absolute, and only DECRC clamps it), and for
/// one at a pending wrap over a null cell that keeps a pen (`keeps_pen`), which saving it in place
/// would print over (also above the screen, at its line in the history). Not with the alternate
/// screen up (its saved line cannot be below its screen without its own history, which no stream
/// makes, and its slot is not the main one's), nor past xterm.js's scrollback (its ED 3 moves the
/// saved line by that at most). A cold history counts as the rows its lines take at this width
/// (P20: a restored engine's ED 3 moves the saved line by its cold rows too).
fn saved_ahead(term: &Term<Silent>, cold: &Cold, keeps_pen: impl Fn(&Cell) -> bool) -> Option<(usize, usize)> {
    let grid = term.grid();
    let saved = &grid.saved_cursor;
    let line = saved.point.line.0;
    let (cols, screen) = (grid.columns(), grid.screen_lines());
    if term.mode().contains(TermMode::ALT_SCREEN) || (line < screen as i32 && !saved_over_pen_null(grid, keeps_pen)) {
        return None;
    }
    // Its line counted from the oldest row of the history (xterm.js's absolute `savedY`).
    let at = usize::try_from((cold.rows_now(cols) + grid.history_size()) as i32 + line).ok()?;
    let scaffold = at.saturating_sub(screen - 1);
    (scaffold + screen <= super::cold::SCROLLBACK_LINES).then_some((scaffold, at.min(screen - 1)))
}

/// The saved cursor is at a pending wrap, and where DECRC puts it (its line clamped to the screen)
/// is a null cell that keeps a pen.
fn saved_over_pen_null(grid: &Grid<Cell>, keeps_pen: impl Fn(&Cell) -> bool) -> bool {
    let saved = &grid.saved_cursor;
    if !saved.input_needs_wrap {
        return false;
    }
    let row = &grid[Line(saved.point.line.0.clamp(0, grid.screen_lines() as i32 - 1))];
    let at = pending_wrap_cell(row, saved.point.column, grid.columns());
    !printed(&row[at]) && keeps_pen(&row[at])
}

/// The cell a wrap pending after `column` of `row` was entered on: the column (at most the
/// screen's last, `cols - 1`), or the first half of a wide char whose second half it is.
fn pending_wrap_cell(row: &Row<Cell>, column: Column, cols: usize) -> Column {
    let column = column.min(Column(cols - 1));
    if row[column].flags.contains(Flags::WIDE_CHAR_SPACER) && column.0 > 0 { column - 1 } else { column }
}

/// The saved cursor, written first, in a terminal just reset, where [`saved_ahead`] says; returns
/// whether it was. DECSC can only save a line on the screen, but ED 3 leaves `savedY` as it is
/// while the scrollback above goes: DECSC under as many rows of scrollback as the saved line will
/// be below the screen's top once the history is written, then ED 3 and ED 2 clear the
/// scaffolding (and the cell printed to reach a pending wrap).
fn save_ahead(term: &Term<Silent>, cold: &Cold, keeps_pen: impl Fn(&Cell) -> bool, out: &mut Vec<u8>) -> bool {
    let Some((scaffold, row)) = saved_ahead(term, cold, keeps_pen) else { return false };
    let grid = term.grid();
    let saved = &grid.saved_cursor;
    let (cols, screen) = (grid.columns(), grid.screen_lines());
    cup(out, screen - 1, 0);
    out.resize(out.len() + scaffold, b'\n');
    let mut rows = Rows::default();
    if saved.input_needs_wrap {
        // xterm.js's `savedX == cols`: the last cell printed (it is cleared below).
        cup(out, row, cols - 1);
        out.push(b' ');
    } else {
        cup(out, row, saved.point.column.0);
    }
    save_cursor(out, &mut rows, saved, term.active_charset(), saved_extended(term), saved_mapping(term));
    rows.set_pen(out, Pen::default());
    out.extend_from_slice(b"\x1b[3J\x1b[2J\x1b[H");
    true
}

/// The snapshot of `term` and its cold history: a VT stream that rebuilds the state in a terminal
/// just reset (`ESC c`, written by the client first). It writes, in order: the cold history; with
/// the alternate screen up, the main screen and its cursor, then `?1049h`; the active screen's
/// rows; the saved cursor, scroll region, modes, title; then the cursor (a pending wrap by
/// rewriting the last cell), its pen, the character sets and the cursor's visibility. It never
/// writes a query.
pub fn write(term: &Term<Silent>, cold: &Cold, win32: bool, out: &mut Vec<u8>) {
    let cols = term.columns();
    // A logical line the cold part holds only the start of continues in the hot part.
    let screen = term.screen_lines();
    let dead = dead_links(term);
    alt_saved_cursor(term, out);
    let saved_below = {
        let r = Rows { dead: dead.clone(), ..Rows::default() };
        save_ahead(term, cold, |c| r.keeps_pen(c), out)
    };
    let mut rows = cold.write_to(out, cols, screen, &|id| term.link_alive(&Hyperlink::with_url_id(None::<&str>, String::new(), id)));
    rows.dead = dead;
    // Dead links are made dead again in the main screen's rows (`?1049h` takes the saved cursor's
    // slot: not when it is written ahead).
    rows.dead_ok = !saved_below;
    let main = term.main_grid();
    // The oldest row continues one no longer there (`CSI S` or DL removed it).
    if cold.is_empty() && main[Line(-(main.history_size() as i32))].wrapped() {
        start_wrapped(out, cols, screen, false);
        rows.set_open();
    }
    let mode = *term.mode();
    if mode.contains(TermMode::ALT_SCREEN) {
        grid_rows(&mut rows, main, out);
        // The main buffer's own tab stops and scroll region, set while it is the active one (the
        // cursor goes where it is below: DECSTBM homes it).
        tab_stops(out, term.tab_stops().0, cols);
        let region = term.main_scroll_region();
        if region != (Line(0)..Line(screen as i32)) {
            let _ = write!(out, "\x1b[{};{}r", region.start.0 + 1, region.end.0);
        }
        // `?1049h` saves the main cursor with its pen, as when the application entered it.
        cup(out, main.cursor.point.line.0 as usize, main.cursor.point.column.0);
        rows.dead_ok = false;
        rows.set_pen(out, Pen::of(&main.cursor.template));
        out.extend_from_slice(b"\x1b[?1049h");
        // xterm.js fills the alternate screen with the pen's background: clear it with the
        // default one, so erased cells skipped below are the default.
        rows.set_pen(out, Pen::default());
        out.extend_from_slice(b"\x1b[2J\x1b[H");
        rows.open = false;
        if term.grid()[Line(0)].wrapped() {
            start_wrapped(out, cols, screen, true);
            rows.set_open();
        }
    }
    let grid = term.grid();
    grid_rows(&mut rows, grid, out);
    rows.dead_ok = false;

    // The saved cursor (DECSC), unless it is the reset one.
    let saved = &grid.saved_cursor;
    let active = term.active_charset();
    // The saved line is absolute (P7, as xterm.js's `savedY`): above the screen once its row scrolled
    // into the history, below it after the rows shrank. DECRC clamps it to the screen, so the
    // snapshot saves it there, unless it was saved below the screen already (above).
    let line = saved.point.line.0.clamp(0, grid.screen_lines() as i32 - 1) as usize;
    let moved = line != 0 || saved.point.column.0 != 0 || saved.input_needs_wrap;
    // The pen holds a link xterm.js dropped: made dead as the saved cursor is saved (`?1049h`
    // saves as DECSC does), where nothing ends it after (a pending wrap is reached by printing).
    let cursor = &grid.cursor;
    let dead_pen = !saved_below && !mode.contains(TermMode::ALT_SCREEN) && !cursor.input_needs_wrap && cursor.template.hyperlink().is_some_and(|l| !term.link_alive(&l));
    if !saved_below && (moved || Pen::of(&saved.template) != Pen::default() || saved.charsets != Charsets::default() || saved_extended(term) || saved_mapping(term) != StandardCharset::Ascii || rows.clobbered || dead_pen) {
        // A wrap pending when it was saved is saved with it (xterm.js's `savedX == cols`), and one
        // a zero-width char went past (P23: `savedX == cols + 1`): printed there after an SGR (so
        // that it joins nothing), it takes xterm.js's `x` one further.
        let unprinted = if saved.input_needs_wrap {
            let unprinted = reach_pending_wrap(out, &mut rows, &grid[Line(line as i32)], line, saved.point.column, cols);
            if term.xterm_saved_overflow()[usize::from(mode.contains(TermMode::ALT_SCREEN))] {
                overflow(out, &mut rows, &saved.template);
            }
            unprinted
        } else {
            cup(out, line, saved.point.column.0);
            None
        };
        save_cursor_with(out, &mut rows, saved, active, saved_extended(term), saved_mapping(term), dead_pen);
        if dead_pen {
            // The pen's SGR is written again below, and sets `HAS_EXTENDED` for the dead link.
            rows.pen = None;
            rows.link = cursor.template.hyperlink();
        }
        if let Some((x, bg)) = unprinted {
            cup(out, line, x);
            let pen = rows.erase_pen(bg);
            rows.set_pen(out, pen);
            out.extend_from_slice(b"\x1b[X");
        }
    }
    let region = term.scroll_region();
    if region != (Line(0)..Line(grid.screen_lines() as i32)) {
        let _ = write!(out, "\x1b[{};{}r", region.start.0 + 1, region.end.0);
    }
    for (on, set) in [
        (mode.contains(TermMode::APP_CURSOR), &b"\x1b[?1h"[..]),
        (mode.contains(TermMode::APP_KEYPAD), b"\x1b="),
        (mode.contains(TermMode::MOUSE_X10), b"\x1b[?9h"),
        (mode.contains(TermMode::MOUSE_REPORT_CLICK), b"\x1b[?1000h"),
        (mode.contains(TermMode::MOUSE_DRAG), b"\x1b[?1002h"),
        (mode.contains(TermMode::MOUSE_MOTION), b"\x1b[?1003h"),
        (mode.contains(TermMode::UTF8_MOUSE), b"\x1b[?1005h"),
        (mode.contains(TermMode::SGR_MOUSE), b"\x1b[?1006h"),
        (mode.contains(TermMode::FOCUS_IN_OUT), b"\x1b[?1004h"),
        (mode.contains(TermMode::BRACKETED_PASTE), b"\x1b[?2004h"),
        (!mode.contains(TermMode::ALTERNATE_SCROLL), b"\x1b[?1007l"),
        (!mode.contains(TermMode::URGENCY_HINTS), b"\x1b[?1042l"),
        (mode.contains(TermMode::INSERT), b"\x1b[4h"),
        (mode.contains(TermMode::LINE_FEED_NEW_LINE), b"\x1b[20h"),
        // Last: the rows above are written with autowrap on.
        (!mode.contains(TermMode::LINE_WRAP), b"\x1b[?7l"),
        // After the rows too: with it, a CUB from the first column would go up a row.
        (term.reverse_wraparound(), b"\x1b[?45h"),
        (win32, b"\x1b[?9001h"),
    ] {
        if on {
            out.extend_from_slice(set);
        }
    }
    // DECSCUSR only if the application set one: Kaava's own cursor otherwise.
    if let Some(style) = term.cursor_style_set() {
        let shape = match style.shape {
            CursorShape::Underline => 3,
            CursorShape::Beam => 5,
            _ => 1,
        };
        let _ = write!(out, "\x1b[{} q", shape + u8::from(!style.blinking));
    }
    if let Some(title) = term.title() {
        out.extend_from_slice(b"\x1b]2;");
        push_clean(out, title);
        out.push(0x07);
    }

    // The active buffer's tab stops (TBC, then HTS at each), before the cursor goes where it is.
    let (main_tabs, alt_tabs) = term.tab_stops();
    tab_stops(out, if mode.contains(TermMode::ALT_SCREEN) { alt_tabs } else { main_tabs }, cols);
    // The cursor, relative to the region in origin mode.
    let top = if mode.contains(TermMode::ORIGIN) {
        out.extend_from_slice(b"\x1b[?6h");
        region.start.0
    } else {
        0
    };
    let (line, column) = (cursor.point.line, cursor.point.column);
    if cursor.input_needs_wrap {
        // Before the character sets are designated: the cell holds the character as mapped.
        let _ = reach_pending_wrap(out, &mut rows, &grid[line], (line.0 - top).max(0) as usize, column, cols);
        if term.xterm_cursor_x() > cols {
            overflow(out, &mut rows, &cursor.template);
        }
    } else {
        cup(out, (line.0 - top).max(0) as usize, column.0);
    }
    rows.set_pen(out, Pen::of(&cursor.template));
    if !dead_pen {
        rows.set_link(out, cursor.template.hyperlink().filter(|l| term.link_alive(l)));
    }
    hidden_underline_color(out, term, cursor);
    charsets(out, &cursor.charsets, active);
    // What only DECRC makes, from the saved cursor (P11, P15): a character mapping in use that is
    // not the active set's, and a link or an underline style the pen holds without `HAS_EXTENDED`
    // (DECRC of a pen saved without it keeps the `extended` in use). Where the state is the saved
    // one restored (as DECRC left it), DECRC makes it again, the pen's `extended` set first, and
    // the cursor goes back. (Not at a pending wrap: DECRC ends it.)
    let (xpen, saved_bits) = term.xterm_pen();
    let saved_bits = saved_bits[usize::from(mode.contains(TermMode::ALT_SCREEN))];
    let hidden = !xpen.has_extended && (xpen.link.is_some() || xpen.style != 0);
    let mapping = term.xterm_charsets().0;
    let remap = mapping != cursor.charsets[active];
    let pen_restorable = saved_bits == (xpen.underline, false) && Pen::of(&saved.template) == Pen::of(&cursor.template) && xpen.link.as_ref().is_none_or(|l| term.link_alive(l));
    if (hidden || remap) && !cursor.input_needs_wrap && mapping == saved_mapping(term) && (!hidden || pen_restorable) {
        if hidden {
            if let Some(link) = &xpen.link {
                open_link(out, link);
            }
            if xpen.style != 0 {
                out.extend_from_slice(b"\x1b[4:");
                push_num(out, xpen.style as usize);
                out.push(b'm');
            }
        }
        out.extend_from_slice(b"\x1b8");
        cup(out, (line.0 - top).max(0) as usize, column.0);
        if !hidden {
            // DECRC restored the saved pen: the cursor's again.
            rows.pen = None;
            rows.set_pen(out, Pen::of(&cursor.template));
            hidden_underline_color(out, term, cursor);
        }
    }
    if !mode.contains(TermMode::SHOW_CURSOR) {
        out.extend_from_slice(b"\x1b[?25l");
    }
}

/// From a pending wrap, xterm.js's `x == cols + 1` (P23): the pen `pen`'s SGR (a sequence, so the
/// zero-width char after it joins nothing), then a zero-width char, which xterm.js writes past
/// the row.
fn overflow(out: &mut Vec<u8>, rows: &mut Rows, pen: &Cell) {
    rows.set_link(out, None);
    rows.pen = None;
    rows.set_pen(out, Pen::of(pen));
    out.extend_from_slice("\u{301}".as_bytes());
}

/// The tab stops `stops` (by column) where they are not xterm.js's default ones (every 8 columns
/// from the first): TBC 3, then HTS at each, from the first row. The cursor goes where it is
/// afterwards. (A stop past the width, kept from before a narrowing, cannot be set.)
fn tab_stops(out: &mut Vec<u8>, stops: &[bool], cols: usize) {
    let default = |x: usize| x.is_multiple_of(8);
    if (0..cols).all(|x| stops.get(x).copied().unwrap_or_else(|| default(x)) == default(x)) {
        return;
    }
    out.extend_from_slice(b"\x1b[3g");
    for x in (0..cols).filter(|&x| stops.get(x).copied().unwrap_or_else(|| default(x))) {
        csi_n(out, x + 1, b'G');
        out.extend_from_slice(b"\x1bH");
    }
}

/// With the main screen up, the alternate buffer's saved cursor, which xterm.js keeps across
/// `?1049l` (P22: `Term::alt_grid`): entering it shows it to DECRC. It is saved in the alternate
/// buffer first thing (`?1049h` saves the main cursor, which is the reset one then, and `?1049l`
/// restores it and clears the buffer), with its pen, `HAS_EXTENDED` and mapping.
fn alt_saved_cursor(term: &Term<Silent>, out: &mut Vec<u8>) {
    if term.mode().contains(TermMode::ALT_SCREEN) {
        return;
    }
    let saved = &term.alt_grid().saved_cursor;
    let (bits, mapping) = (term.xterm_pen().1[1].1, term.xterm_charsets().1[1]);
    let moved = saved.point.line.0 != 0 || saved.point.column.0 != 0 || saved.input_needs_wrap;
    if !moved && Pen::of(&saved.template) == Pen::default() && !bits && mapping == StandardCharset::Ascii {
        return;
    }
    let (cols, screen) = (term.columns(), term.screen_lines());
    out.extend_from_slice(b"\x1b[?1049h");
    let line = saved.point.line.0.clamp(0, screen as i32 - 1) as usize;
    let mut rows = Rows::default();
    // xterm.js's `savedX`: a number, kept as it is while the buffer is not shown, also across a
    // resize. A wrap pending when it was saved is one past the column it was saved at, which is
    // `cols` only while the width is the one it was saved at.
    // (P23's `savedX == cols + 1` is one more.)
    let over = saved.input_needs_wrap && term.xterm_saved_overflow()[1];
    let saved_x = saved.point.column.0 + usize::from(saved.input_needs_wrap) + usize::from(over);
    if saved_x == cols || saved_x == cols + 1 {
        // `savedX == cols`: the last cell printed (the buffer is cleared below).
        cup(out, line, cols - 1);
        out.push(b' ');
        if saved_x == cols + 1 {
            overflow(out, &mut rows, &saved.template);
        }
    } else {
        // (Past `cols + 1`, CUP stops at the last column: `accept::hidden_state`'s
        // `AltSavedOffScreen`.)
        cup(out, line, saved_x);
    }
    save_cursor(out, &mut rows, saved, CharsetIndex::G0, bits, mapping);
    rows.set_pen(out, Pen::default());
    out.extend_from_slice(b"\x1b[?1049l");
}

/// An underline colour the pen holds and does not show, without an underline: SGR 58 sets it
/// (after the pen's SGR 0, which resets it). (With one, but no `HAS_EXTENDED`, the pen's SGR 4 set
/// the bit: only DECRC makes that, see [`write`].)
fn hidden_underline_color(out: &mut Vec<u8>, term: &Term<Silent>, cursor: &alacritty_terminal::grid::Cursor<Cell>) {
    if let Some(c) = term.xterm_pen().0.underline_color.filter(|_| !cursor.template.flags.intersects(Flags::ALL_UNDERLINES)) {
        out.extend_from_slice(b"\x1b[");
        let at = out.len();
        color(out, c, Layer::Underline);
        out.remove(at); // the leading ';'
        out.push(b'm');
    }
}

/// A state [`write`] cannot rebuild in a terminal just reset (docs/plans/2026-11-23-headless-vt.md,
/// Risk 5): only a resize (xterm.js's reflow) makes it, or the VT sequences that would make it
/// would change more than it. Narrow, structural checks, for the fuzzers: a snapshot that does
/// not draw as the reference must be explained by one, and one that does must have none. Of the
/// grids only the active one is checked: what a reference xterm.js shows of the buffer (under the
/// alternate screen, the main one's cells would show after `?1049l`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unwritable {
    /// The alternate screen holds lines above its screen (an empty alternate buffer keeps its
    /// `maxLength` when its rows shrink): its lines scroll away as they are written.
    AltHistory,
    /// The saved cursor is past the screen's right edge (xterm.js leaves `savedX` past it when
    /// the columns shrink), or below it where [`save_ahead`] cannot put it (the
    /// alternate screen, a cold history, or too far below).
    SavedOffScreen,
    /// A cell only a reflow makes: a wide char without its second half after it (also in the
    /// last column), or a wide char of width 1
    /// (`copyCellsFrom`'s combined-data FIXME). Printing always makes both halves.
    ReflowOnlyCell,
    /// The cursor at a pending wrap over a cell that is not printed (erased after the wrap was
    /// pending): only printing that cell reaches the pending wrap, and DECSC/DECRC, the other way
    /// there, would take the saved cursor's place. Or the saved cursor at a pending wrap over a null
    /// cell that keeps a pen, where [`save_ahead`] cannot save it before the rows are written (a
    /// space printed there, then erased again, keeps only the background).
    PendingWrapOverErased,
    /// A null cell that keeps a pen (or a link) in the last column of the screen's last row, where
    /// [`last_cell_by_ri`] cannot make it: a screen of one row (the wrap that makes it scrolls the
    /// row itself away), a row continuing another across the screen's first two rows, or a first
    /// row ending with such a cell too.
    PenNullInTheLastCell,
    /// The cursor above the scroll region in origin mode, where CUP (relative to the region) cannot
    /// put it: it is written at the region's top. (The review's negative-line audit failure:
    /// `CSI 18446744073709551615;2H`, the line cast as it was.)
    OriginAboveRegion,
    /// A wide char's second half with no first half before it, where `Rows::row` cannot make it
    /// with ICH (a wide char two cells back, ICH 1 at its second half): in the first two columns
    /// (ICH leaves it two cells on at least; only a reflow puts it there), or after cells it would
    /// have to write again that are wide or keep a pen.
    LoneSecondHalf,
    /// A link xterm.js has dropped (P13: no line marker of it is left), in a cell of the screen or
    /// its history, or in the pen: its cells keep the url id, drawn underlined, and nothing opens.
    /// Only a line that held it leaving the buffer makes one; the snapshot writes those cells
    /// without a link.
    DeadLink,
}

/// Where a reason of [`unwritable`] makes the snapshot drawn differ from the state, in the
/// canonical dump (`canonical::dump`, `xterm-dump.mjs`) of a terminal it is drawn into: the
/// fuzzers compare everything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// `n` cells of a row from column `x`, every field: the row `up` rows up from the screen's
    /// last (1: the last row; past the screen, the history, bottom-aligned).
    Cells { up: usize, x: usize, n: usize },
    /// Every line above the screen, and how many there are.
    History,
    /// Every line from the row `up` rows up from the screen's last, and above, and how many there
    /// are: printing what only a reflow made lays out the rest of its line, and every row above
    /// it, again.
    Above { up: usize },
    /// The saved cursor's position (the `saved` line's column and row).
    SavedAt,
    /// The cursor's position.
    CursorAt,
    /// The link of a cell or a pen where the state's is one xterm.js dropped (its dump: `?`) and
    /// the drawn one has none.
    DeadLinks,
    /// The link of a cell or a pen: which cells share one xterm.js link (one OSC 8 printed across
    /// rows and lines) is not written, each run of a link being opened anew, so they can die apart
    /// (the continuation check only).
    LinkLiveness,
}

/// What [`write`] cannot rebuild of `term`'s state (none: it draws as the state is).
pub fn unwritable(term: &Term<Silent>, cold: &Cold) -> Vec<Unwritable> {
    let mut found: Vec<Unwritable> = unwritable_where(term, cold).into_iter().map(|(why, _)| why).collect();
    found.dedup();
    found
}

/// [`unwritable`], each reason with where it shows ([`Spot`]); a reason can be found more than once.
pub fn unwritable_where(term: &Term<Silent>, cold: &Cold) -> Vec<(Unwritable, Vec<Spot>)> {
    let mut found = Vec::new();
    let alt = term.mode().contains(TermMode::ALT_SCREEN);
    let grid = term.grid();
    let (cols, screen) = (grid.columns(), grid.screen_lines());
    let up = |y: i32| (screen as i32 - y) as usize;
    let lines = -(grid.history_size() as i32)..screen as i32;
    if alt && grid.history_size() > 0 {
        found.push((Unwritable::AltHistory, vec![Spot::History]));
    }
    let saved = &grid.saved_cursor;
    // (`savedX == cols + 1`, P23, is written: past it only a resize of a hidden alternate buffer.)
    let past_edge = saved.point.column.0 + usize::from(saved.input_needs_wrap) > cols;
    if past_edge || (saved.point.line.0 >= screen as i32 && saved_ahead(term, cold, pen_null).is_none()) {
        found.push((Unwritable::SavedOffScreen, vec![Spot::SavedAt]));
    }
    let mut reflow_only = Vec::new();
    for y in lines.clone() {
        let cells = &grid[Line(y)][..];
        let cells = &cells[..cells.len().min(cols)];
        for (x, c) in cells.iter().enumerate() {
            let after = cells.get(x + 1).is_some_and(|n| n.flags.contains(Flags::WIDE_CHAR_SPACER));
            if c.flags.contains(Flags::WIDE_CHAR) && (!after || super::width::char_width(c.c) != Some(2)) {
                // The rows of its line below it too: they are laid out again from it.
                let mut last = y;
                while last + 1 < screen as i32 && grid[Line(last + 1)].wrapped() {
                    last += 1;
                }
                reflow_only.push(Spot::Above { up: up(last) });
            }
        }
    }
    if !reflow_only.is_empty() {
        found.push((Unwritable::ReflowOnlyCell, reflow_only));
    }
    let cursor = &grid.cursor;
    if saved_over_pen_null(grid, pen_null) && saved_ahead(term, cold, pen_null).is_none() {
        let y = saved.point.line.0.clamp(0, screen as i32 - 1);
        let at = pending_wrap_cell(&grid[Line(y)], saved.point.column, cols);
        found.push((Unwritable::PendingWrapOverErased, vec![Spot::SavedAt, Spot::Cells { up: up(y), x: at.0, n: cols - at.0 }]));
    }
    if cursor.input_needs_wrap {
        let row = &grid[cursor.point.line];
        let at = pending_wrap_cell(row, cursor.point.column, cols);
        if !printed(&row[at]) {
            found.push((Unwritable::PendingWrapOverErased, vec![Spot::CursorAt, Spot::Cells { up: up(cursor.point.line.0), x: at.0, n: cols - at.0 }]));
        }
    }
    let dead = |cell: &Cell| cell.url_id() != 0 && cell.hyperlink().is_some_and(|l| !term.link_alive(&l));
    // Made dead again in the main screen's rows, but not where `?1049l` would end a pending wrap
    // (a row's first cell, entered by a wrap), nor with the saved cursor written ahead (its slot).
    let ahead = saved_ahead(term, cold, pen_null).is_some();
    let dead_cell = lines.clone().any(|y| {
        let row = &grid[Line(y)];
        row[..].iter().take(cols).enumerate().any(|(x, c)| dead(c) && (alt || ahead || (x == 0 && row.wrapped() && printed(c))))
    });
    let dead_cold = !alt && cold.url_ids().into_iter().any(|id| !term.link_alive(&Hyperlink::with_url_id(None::<&str>, String::new(), id)));
    let dead_pen = dead(&cursor.template) && (alt || ahead || cursor.input_needs_wrap);
    if dead_cell || dead_cold || dead_pen {
        found.push((Unwritable::DeadLink, vec![Spot::DeadLinks]));
    }
    let rows_writer = Rows::default();
    let mut lone = Vec::new();
    for y in lines {
        let cells = &grid[Line(y)][..];
        let cells = &cells[..cells.len().min(cols)];
        for x in (0..cells.len()).filter(|&x| lone_second_half(cells, x) && !rows_writer.ich_makes(cells, x)) {
            lone.push(Spot::Cells { up: up(y), x: x.saturating_sub(2), n: 3 });
        }
    }
    if !lone.is_empty() {
        found.push((Unwritable::LoneSecondHalf, lone));
    }
    if term.mode().contains(TermMode::ORIGIN) && cursor.point.line < term.scroll_region().start {
        found.push((Unwritable::OriginAboveRegion, vec![Spot::CursorAt]));
    }
    let last = &grid[Line(screen as i32 - 1)][Column(cols - 1)];
    if pen_null(last) && !last.flags.contains(Flags::WIDE_CHAR_SPACER) && !last_cell_by_ri(grid, pen_null) && !pen_null_by_run_end(grid, pen_null) {
        found.push((Unwritable::PenNullInTheLastCell, vec![Spot::Cells { up: 1, x: cols - 1, n: 1 }]));
    }
    found.sort_by_key(|f| f.0);
    found
}

/// DEC private modes a snapshot may set or reset (`write`'s list, the alternate screen, the
/// cursor's visibility, origin mode).
const AUDIT_DEC_MODES: [u32; 17] = [1, 6, 7, 9, 25, 45, 1000, 1002, 1003, 1004, 1005, 1006, 1007, 1042, 1049, 2004, 9001];

/// Checks a snapshot against the sequences [`write`] may write: text, CR, LF, SO, SI; `ESC 7`, `ESC 8`,
/// `ESC =`, `ESC M`, `ESC H`, `ESC ( / ) / * / +` with a set xterm.js has (`StandardCharset::designation`); CSI SGR, CUP, CUU, CUF, CUB, CHA, ECH, ICH, EL, ED 2 and 3, DL, DECSTBM, SM/RM 4
/// and 20, the DEC modes above, DECSCUSR; OSC 2 and OSC 8 with no control characters in them.
/// Anything else (a query, OSC 52, DCS, a C1 control, which xterm.js acts on as it does on the
/// 7-bit form) is reported, with its offset. Defence in depth for the tests and the fuzz: a
/// snapshot is drawn by the client as output, so a sequence in it acts as the app's would.
///
/// The error names what was found and its byte offset, never the bytes: a snapshot is a session's
/// screen (a restored one is decrypted), and an error may reach `supervisor.log`.
pub fn audit(snapshot: &[u8]) -> Result<(), String> {
    let s = std::str::from_utf8(snapshot).map_err(|e| format!("not UTF-8 from byte {}", e.valid_up_to()))?;
    let bad = |at: usize, what: &str| Err(format!("{what} at byte {at}"));
    let mut chars = s.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '\r' | '\n' | '\x0e' | '\x0f' => {}
            '\x1b' => match chars.next().map(|(_, c)| c) {
                Some('7' | '8' | '=' | 'M' | 'H') => {}
                Some('(' | ')' | '*' | '+') => {
                    if !matches!(chars.next(), Some((_, 'B' | '0' | 'A' | '4' | 'C' | 'R' | 'Q' | 'K' | 'Y' | 'E' | 'Z' | 'H' | '='))) {
                        return bad(at, "a character set xterm.js does not have");
                    }
                }
                Some('[') => {
                    let mut body = String::new();
                    let fin = loop {
                        match chars.next() {
                            Some((_, c @ '\x20'..='\x3f')) => body.push(c),
                            Some((_, c @ '\x40'..='\x7e')) => break c,
                            _ => return bad(at, "an unterminated or malformed CSI"),
                        }
                    };
                    let numbers = |p: &str| p.split(';').all(|n| n.is_empty() || n.parse::<u32>().is_ok());
                    let ok = match (fin, body.as_str()) {
                        ('m', p) => p.bytes().all(|b| b.is_ascii_digit() || b == b';' || b == b':'),
                        ('H' | 'r', p) => numbers(p),
                        ('@' | 'A' | 'C' | 'D' | 'G' | 'X' | 'M', p) => p.is_empty() || p.parse::<u32>().is_ok(),
                        ('K', "") | ('J', "2" | "3") | ('h' | 'l', "4" | "20") | ('g', "3") | ('q', "1\"") => true,
                        ('h' | 'l', p) => p.strip_prefix('?').and_then(|m| m.parse::<u32>().ok()).is_some_and(|m| AUDIT_DEC_MODES.contains(&m)),
                        ('q', p) => p.strip_suffix(' ').and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| (1..=6).contains(&n)),
                        _ => false,
                    };
                    if !ok {
                        return bad(at, "a CSI sequence a snapshot does not write");
                    }
                }
                Some(']') => {
                    let mut body = String::new();
                    loop {
                        match chars.next() {
                            Some((_, '\x07')) => break,
                            Some((_, '\x1b')) if chars.peek().is_some_and(|&(_, c)| c == '\\') => {
                                chars.next();
                                break;
                            }
                            Some((_, c)) if c < ' ' || ('\x7f'..='\u{9f}').contains(&c) => return bad(at, "a control character in an OSC"),
                            Some((_, c)) => body.push(c),
                            None => return bad(at, "an unterminated OSC"),
                        }
                    }
                    if !(body.starts_with("2;") || body.starts_with("8;")) {
                        return bad(at, "an OSC other than the title or a link");
                    }
                }
                _ => return bad(at, "an escape sequence a snapshot does not write"),
            },
            c if c < ' ' || ('\x7f'..='\u{9f}').contains(&c) => return bad(at, "a control character"),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::{
        grid::Dimensions,
        index::{Column, Line},
        term::{TermMode, cell::Flags},
        vte::ansi::{CharsetIndex, Color, NamedColor},
    };

    use super::super::{Engine, canonical};
    use crate::vt::{Scanner, VtEvent};

    fn snap(e: &Engine) -> Vec<u8> {
        let mut out = Vec::new();
        e.snapshot(&mut out);
        out
    }

    fn engine(cols: u16, rows: u16, stream: &[u8]) -> Engine {
        let mut e = Engine::new(cols, rows);
        e.feed(stream);
        e
    }

    #[track_caller]
    fn assert_snap(cols: u16, rows: u16, stream: &[u8], want: &[u8]) {
        let got = snap(&engine(cols, rows, stream));
        assert_eq!(String::from_utf8_lossy(&got), String::from_utf8_lossy(want));
    }

    /// A stream with most of what a snapshot must carry (after the research torture stream).
    pub(crate) fn torture() -> Vec<u8> {
        let mut s = String::from("\x1b]0;Kaava torture ✓\x07\x1b[?2004h\x1b[?1004h\x1b[?1000h\x1b[?1006h\x1b[?1h\x1b=\x1b[5 q");
        for n in 0..60 {
            s += &format!(
                "line {n:03} \x1b[1mbold\x1b[22m \x1b[2mdim\x1b[22m \x1b[3mital\x1b[23m \x1b[4mul\x1b[24m \x1b[4:3mcurly\x1b[4:0m \x1b[21mdbl\x1b[24m \x1b[5mblink\x1b[25m \x1b[7minv\x1b[27m \x1b[8mhid\x1b[28m \x1b[9mstrike\x1b[29m \x1b[53mover\x1b[55m\r\n"
            );
            s += &format!(
                "\x1b[3{}m16c\x1b[9{}mbright\x1b[38;5;{}m256\x1b[38;2;{};{};{}mtrue\x1b[48;2;20;40;{}mbg\x1b[58;2;255;0;0m\x1b[4mulc\x1b[0m 日本語テキスト 🚀✅ ✓✗ ❤️ e\u{301} a\u{308} 한국어 ─│┌┐ 🇯🇵 \x1b]8;;https://example.com/{n}\x1b\\link{n}\x1b]8;;\x1b\\\r\n",
                n % 8,
                n % 8,
                n * 4 % 256,
                n * 4,
                255 - n * 4,
                128,
                n * 4
            );
            if n % 10 == 0 {
                s += &format!("{}\r\n", "wrap-me-".repeat(40));
                s += "\x1b(0lqqqqk\x1b(B box\r\n";
                s += "\x1b[44m\x1b[Kblue to the end\x1b[0m\r\n";
                s += "tab\there\x1b[5Gerased\x1b[2X\r\n";
            }
        }
        s += "\x1b[>5u\r\n\r\n\r\n\r\n\r\n\r\n";
        for f in 0..20 {
            s += "\x1b[?2026h\x1b[6A\r";
            for l in 0..6 {
                s += &format!("\x1b[2K\x1b[38;2;214;178;94m{}\x1b[0m │ frame {f:05} row {l} {}\x1b[K\r\n", ['⠋', '⠙', '⠹', '⠸'][f % 4], "·".repeat((f + l) % 40));
            }
            s += "\x1b[?2026l";
        }
        s += "\x1b[3;18r\x1b[18;1Hin scroll region A\r\nin scroll region B\r\n\x1b[r";
        s += "\x1b[?25l\x1b[10;20Hcursor here";
        s.into_bytes()
    }

    /// A fresh engine fed the snapshot snapshots to the same bytes (G11), and has the same state.
    #[track_caller]
    fn assert_round_trip(cols: u16, rows: u16, stream: &[u8]) -> Vec<u8> {
        let a = engine(cols, rows, stream);
        let first = snap(&a);
        let b = Engine::restore(cols, rows, &first);
        let second = snap(&b);
        assert!(first == second, "snapshots differ:\n{}\n---\n{}", String::from_utf8_lossy(&first), String::from_utf8_lossy(&second));
        let (ta, tb) = (a.term(), b.term());
        assert_eq!(ta.grid().cursor.point, tb.grid().cursor.point);
        assert_eq!(ta.grid().cursor.input_needs_wrap, tb.grid().cursor.input_needs_wrap);
        assert_eq!(ta.grid().saved_cursor.point, tb.grid().saved_cursor.point);
        assert_eq!(*ta.mode() & !TermMode::KITTY_KEYBOARD_PROTOCOL, *tb.mode());
        assert_eq!(ta.title(), tb.title());
        assert_eq!(ta.scroll_region(), tb.scroll_region());
        first
    }

    #[test]
    fn round_trip_is_idempotent() {
        assert_round_trip(120, 30, &torture());
        // The torture prefix with the cursor moved up, content below it.
        let mut up = torture();
        up.extend_from_slice(b"\x1b[?25h\x1b[10;1H");
        assert_round_trip(120, 30, &up);
        // Enough history to fill the cold part, at another size.
        let mut long = Vec::new();
        for n in 0..3_000 {
            long.extend_from_slice(format!("\x1b[3{}mline {n}\x1b[0m {}\r\n", n % 8, "x".repeat(n % 150)).as_bytes());
        }
        assert_round_trip(80, 24, &long);
        // The alternate screen with history: the main screen is written first, then its cursor.
        let mut alt = long.clone();
        alt.extend_from_slice(b"\x1b[5;7H\x1b[1;31m\x1b[?1049h\x1b[0mfull screen\x1b[3;3Hthere\x1b7\x1b[20;1H");
        let s = assert_round_trip(80, 24, &alt);
        assert!(s.windows(8).any(|w| w == b"\x1b[?1049h"), "the alternate screen is entered");
        let b = Engine::restore(80, 24, &s);
        assert!(b.mode().contains(TermMode::ALT_SCREEN));
        let main = b.term().main_grid();
        assert_eq!((main.cursor.point.line, main.cursor.point.column), (Line(4), Column(6)), "the main cursor, for ?1049l");
        assert!(main.cursor.template.flags.contains(Flags::BOLD));
        assert_eq!(b.term().grid()[Line(4)][Column(6)].c, 'f', "written where the main cursor was");
        assert_eq!((b.term().grid().saved_cursor.point.line, b.term().grid().saved_cursor.point.column), (Line(2), Column(7)));
        assert!(main.history_size() > 0 && b.cold().line_count() > 0);
    }

    #[test]
    fn erased_cells_stay_erased_and_written_spaces_stay_written() {
        assert_snap(10, 3, b"ab  c", b"ab  c\r\n\r\n\x1b[1;6H");
        assert_snap(10, 3, b"abcdef\x1b[3G\x1b[2X", b"ab\x1b[2Cef\r\n\r\n\x1b[1;3H");
        let e = Engine::restore(10, 3, &snap(&engine(10, 3, b"abcdef\x1b[3G\x1b[2X")));
        let row = &e.term().grid()[Line(0)];
        assert!(row[Column(1)].flags.contains(Flags::WRITTEN));
        assert!(!row[Column(2)].flags.contains(Flags::WRITTEN));
        assert!(row[Column(4)].flags.contains(Flags::WRITTEN));
    }

    #[test]
    fn trailing_background_cells_are_null_cells_with_background() {
        assert_snap(10, 3, b"ab\x1b[41m\x1b[K\x1b[0m", b"ab\x1b[0;41m\x1b[K\x1b[0m\r\n\r\n\x1b[1;3H");
        // An erased run with a background inside a row: ECH, then move over it.
        assert_snap(10, 3, b"abcdef\x1b[1;2H\x1b[42m\x1b[2X\x1b[0m", b"a\x1b[0;42m\x1b[2X\x1b[2C\x1b[0mdef\r\n\r\n\x1b[1;2H");
    }

    #[test]
    fn wrapped_rows_are_written_without_a_line_break() {
        assert_snap(4, 3, b"abcdefg", b"abcdefg\r\n\x1b[2;4H");
        let e = Engine::restore(4, 3, &snap(&engine(4, 3, b"abcdefg")));
        assert!(e.term().grid()[Line(1)].wrapped());
        // A wide char that did not fit leaves its placeholder, which is not printed: the row
        // wraps over it as over any erased last cell (below).
        assert_snap(4, 3, "abc日".as_bytes(), "abc日\r\x1b[2X日\r\n\x1b[2;3H".as_bytes());
        // A wrapped row whose first cell was erased later is entered with a printed space.
        assert_snap(4, 3, b"abcdefg\x1b[2;1H\x1b[X", b"abcd \x1b[D\x1b[X\x1b[1Cfg\r\n\x1b[2;1H");
    }

    /// The cells of a row as `(char, written)`, and whether it is wrapped.
    fn cells(e: &Engine, line: i32) -> (String, bool) {
        let row = &e.term().grid()[Line(line)];
        let text = (0..e.term().columns()).map(|x| if row[Column(x)].flags.contains(Flags::WRITTEN) { row[Column(x)].c } else { '_' }).collect();
        (text, row.wrapped())
    }

    #[test]
    fn a_row_that_continues_over_an_erased_last_cell_still_wraps() {
        // The review's case: 'y' overwrites the wide char's first half, which erases its second
        // half (the last cell) while the row still continues on the next. CUF stops short of
        // xterm.js's pending wrap, so a wide char that does not fit wraps the row instead.
        let stream = "abcdefgh日X\x1b[1;9Hy".as_bytes();
        let s = snap(&engine(10, 3, stream));
        assert_eq!(String::from_utf8_lossy(&s), "abcdefghy日\r\x1b[2XX\r\n\x1b[1;10H");
        let e = Engine::restore(10, 3, &s);
        assert_eq!(cells(&e, 0), ("abcdefghy_".into(), false));
        assert_eq!(cells(&e, 1), ("X_________".into(), true), "the row is wrapped, X in its first cell");
        // The erased last cell keeps its background, and a run of erased cells before it.
        let s = assert_round_trip(10, 3, b"abcdefghij\x1b[44mk\x1b[1;4H\x1b[K\x1b[0m");
        assert_eq!(String::from_utf8_lossy(&s), "abc\x1b[0;44m\x1b[7X\x1b[6C\u{65e5}\r\x1b[0m\x1b[2X\x1b[0;44mk\x1b[0m\x1b[K\r\n\x1b[1;4H");
        let e = Engine::restore(10, 3, &s);
        assert_eq!(e.term().grid()[Line(0)][Column(9)].bg, Color::Named(NamedColor::Blue));
        assert_eq!(cells(&e, 1), ("k_________".into(), true));
        // A whole row erased, still continuing.
        assert_round_trip(10, 3, b"0123456789abc\x1b[1;1H\x1b[2K");
    }

    #[test]
    fn a_first_row_continuing_one_no_longer_there_stays_wrapped() {
        // CSI S (P7: no history) and DL leave the buffer's first row wrapped, as in xterm.js.
        for stream in [&b"0123456789abc\x1b[S"[..], b"0123456789abc\x1b[H\x1b[M", b"\x1b[?1049h0123456789abc\x1b[S"] {
            let s = assert_redraws(10, 3, stream);
            let e = Engine::restore(10, 3, &s);
            assert!(e.term().grid()[Line(0)].wrapped(), "{stream:?}: {s:?}");
        }
    }

    /// A fresh engine given the snapshot has the same state, cell for cell (the engine keeps
    /// xterm.js's model, P7: this is drawing it), and the round trip holds (G11).
    #[track_caller]
    fn assert_redraws(cols: u16, rows: u16, stream: &[u8]) -> Vec<u8> {
        let s = assert_round_trip(cols, rows, stream);
        let a = engine(cols, rows, stream);
        assert_eq!(canonical::dump(&Engine::restore(cols, rows, &s)), canonical::dump(&a), "{:?}", String::from_utf8_lossy(&s));
        assert_eq!(super::audit(&s), Ok(()));
        s
    }

    #[test]
    fn null_cells_keep_their_pen() {
        // A wide char that did not fit leaves a null cell with the pen in the last column; the
        // row below lost its wrap (EL), so the row no longer continues.
        assert_redraws(10, 3, "abcdefghi\x1b[1;7m日\x1b[0m\x1b[2;1H\x1b[Kx".as_bytes());
        // A print into a wide char's second half leaves its first half a null cell with the pen.
        assert_redraws(10, 3, "ab日cd\x1b[4;9m\x1b[1;4Hx\x1b[0m".as_bytes());
        assert_redraws(10, 3, "\x1b]8;;http://x\x1b\\ab日日cd\x1b[1;4Hx\x1b[1;6Hy\x1b]8;;\x1b\\".as_bytes());
        // At a row's end, before the wide char's second half is the last column.
        assert_redraws(10, 3, "abcdefgh日\x1b[7m\x1b[1;10Hz\x1b[0m".as_bytes());
    }

    #[test]
    fn a_row_scrolled_in_by_a_wrap_is_cleared_from_the_pen_s_background() {
        // xterm.js fills a row that scrolls in with the background of the pen that wrapped
        // into it; the rest of the row is the default background here.
        assert_redraws(4, 2, b"ab\r\n\x1b[44mcdef\x1b[0mg\x1b[44mh\x1b[0m\r\nij");
        assert_redraws(4, 2, b"\x1b[44mabcdefghijkl\x1b[0m\x1b[3D\x1b[K");
    }

    #[test]
    fn a_zero_width_char_that_joined_nothing_is_written_apart() {
        // P7: a combining mark after a sequence joins nothing (a cell of width 0, with content):
        // a CSI before it keeps it apart in xterm.js too.
        let s = assert_redraws(10, 3, "a\x1b[1m\u{301}b\x1b[0m".as_bytes());
        assert!(String::from_utf8_lossy(&s).contains("\x1b[0;1m\u{301}"), "{s:?}");
        assert_redraws(4, 3, "abcd\x1b[m\u{301}x".as_bytes());
    }

    #[test]
    fn a_saved_cursor_keeps_its_pending_wrap() {
        // xterm.js saves `x == cols` (its dump's `saved 10 0`): DECSC there, not in the last cell.
        let s = assert_round_trip(10, 3, b"0123456789\x1b7\x1b[H");
        assert_eq!(String::from_utf8_lossy(&s), "0123456789\r\n\r\n\x1b[1;10H9\x1b7\x1b[1;1H");
        let e = Engine::restore(10, 3, &s);
        assert!(e.term().grid().saved_cursor.input_needs_wrap);
        // Over a cell erased since, a space stands in, erased again once saved.
        let s = assert_round_trip(10, 3, b"0123456789\x1b7\x1b[1;10H\x1b[X\x1b[H");
        assert_eq!(String::from_utf8_lossy(&s), "012345678\r\n\r\n\x1b[1;10H \x1b7\x1b[1;10H\x1b[X\x1b[1;1H");
        // A saved line scrolled above the screen is saved on its first row, as DECRC restores it.
        let s = snap(&engine(10, 3, b"\x1b[2;5H\x1b7\r\n\r\n\r\n\r\n"));
        assert!(String::from_utf8_lossy(&s).ends_with("\x1b[1;5H\x1b7\x1b[3;1H"), "{s:?}");
    }

    /// `assert_redraws` for an engine fed `stream` at `cols` x `rows`, then resized.
    #[track_caller]
    fn assert_redraws_resized(cols: u16, rows: u16, stream: &[u8], to: (u16, u16)) -> (Engine, Vec<u8>) {
        let mut a = engine(cols, rows, stream);
        a.resize(to.0, to.1);
        let s = snap(&a);
        let b = Engine::restore(to.0, to.1, &s);
        assert_eq!(canonical::dump(&b), canonical::dump(&a), "{:?}", String::from_utf8_lossy(&s));
        assert!(snap(&b) == s, "the round trip differs:\n{}\n---\n{}", String::from_utf8_lossy(&s), String::from_utf8_lossy(&snap(&b)));
        assert_eq!(super::audit(&s), Ok(()));
        (a, s)
    }

    #[test]
    fn a_saved_cursor_below_the_screen_is_saved_there() {
        // xterm.js's `savedY` is absolute: once the rows shrink, the saved line can be below the
        // screen (DECRC then clamps it). A snapshot saves it there: DECSC on the last row with
        // as many rows of scrollback above as it lies below, which ED 3 then clears (it leaves
        // `savedY` as it is).
        let (a, _) = assert_redraws_resized(10, 6, b"top\x1b[5;3H\x1b[1;31m\x1b7\x1b[0m\x1b[1;1Hx", (10, 2));
        assert_eq!(a.term().grid().saved_cursor.point.line.0, 4, "below a screen of 2 rows");
        // ED 3 itself puts it there (no resize, so a pending wrap is kept), here with history
        // above it again.
        let mut lines: Vec<u8> = (0..10).flat_map(|n| format!("line {n}\r\n").into_bytes()).collect();
        lines.extend_from_slice(b"\x1b[3;1H0123456789\x1b7\x1b[3J\x1b[3;1H\r\na\r\nb\r\nc");
        let s = assert_redraws(10, 3, &lines);
        let a = engine(10, 3, &lines);
        let saved = &a.term().grid().saved_cursor;
        assert!(saved.point.line.0 >= 3 && saved.input_needs_wrap && a.term().grid().history_size() > 0, "{:?}", saved.point);
        // Saved 7 rows down (10 after ED 3, less the 3 rows scrolled since): 5 below the last
        // row, under the 3 rows of history.
        assert_eq!(saved.point.line.0, 7);
        assert!(String::from_utf8_lossy(&s).starts_with("\x1b[3;1H\n\n\n\n\n\n\n\n\x1b[3;10H \x1b7\x1b[3J\x1b[2J\x1b[H"), "{:?}", String::from_utf8_lossy(&s));
        // Also past the rows a restored engine keeps hot while it reads them (P20: its ED 3 moves
        // the saved line by its cold rows too), but not past xterm.js's scrollback.
        let hot = super::super::hot_lines(10, 3) + super::super::DRAIN_SLACK;
        for (lfs, written) in [(hot - 2, true), (3_000, true), (12_000, false)] {
            let far = format!("{}\x1b[3;1H\x1b7\x1b[3J", "\n".repeat(lfs));
            let e = engine(10, 3, far.as_bytes());
            let s = snap(&e);
            assert_eq!(s.starts_with(b"\x1b[3;1H\n"), written, "{lfs} line feeds: saved at {:?}", e.term().grid().saved_cursor.point);
            if written {
                assert_redraws(10, 3, far.as_bytes());
            }
        }
        // And under a cold history: its rows at the width count (the review's I7).
        let mut long: Vec<u8> = (0..3_000).flat_map(|n| format!("{n} {}\r\n", "w".repeat(n % 23)).into_bytes()).collect();
        long.extend_from_slice(b"\x1b[2J\x1b[6;1H\x1b7\x1b[1;1H");
        let (e, s) = assert_redraws_resized(10, 8, &long, (10, 3));
        assert!(e.term().grid().saved_cursor.point.line.0 >= 3 && !e.cold().is_empty());
        assert!(s.starts_with(b"\x1b[3;1H\n"));
        assert_eq!(super::unwritable(e.term(), e.cold()), vec![]);
    }

    #[test]
    fn a_second_half_without_its_first_is_made_with_ich() {
        // ICH 1 at a wide char's second half nulls its first half and moves the second on.
        let s = assert_redraws(10, 2, "abc日\x1b[1;5H\x1b[@\x1b[1;8Hz".as_bytes());
        assert!(String::from_utf8_lossy(&s).contains("\x1b[@"), "{s:?}");
        // With printed cells and a background next to it.
        assert_redraws(10, 2, "ab\x1b[44mc日\x1b[0m\x1b[1;5H\x1b[@\x1b[1;4Hq\x1b[1;5H\x1b[44m\x1b[X\x1b[0m".as_bytes());
    }

    #[test]
    fn a_saved_pending_wrap_over_a_null_cell_with_a_pen_is_saved_before_the_rows() {
        // Saved at a pending wrap; then a wide char that did not fit left a null cell with its pen
        // there. Reaching the pending wrap in place would print over it: it is saved first.
        let stream = "abcdef\x1b7\x1b[1;1Habcde\x1b[31m日\x1b[0m";
        let s = assert_redraws(6, 3, stream.as_bytes());
        assert!(s.starts_with(b"\x1b[3;1H\x1b[1;6H "), "{:?}", String::from_utf8_lossy(&s));
        // Also from a line above the screen, DECRC's row (the first) holding such a cell: saved at
        // its line in the history.
        let above = "abcdef\x1b7\r\n\r\n\r\n\x1b[1;1Habcde\x1b[31m日\x1b[0m".to_string();
        let e = engine(6, 3, above.as_bytes());
        assert!(e.term().grid().saved_cursor.point.line.0 < 0);
        assert_redraws(6, 3, above.as_bytes());
    }

    #[test]
    fn a_one_row_main_screen_starts_on_a_wrapped_row() {
        // ED 3 removed the row the screen's continues: the junk row that wraps into it is
        // removed by ED 3 again.
        let s = assert_redraws(5, 1, b"abcdefgh\x1b[3J");
        assert!(Engine::restore(5, 1, &s).term().grid()[Line(0)].wrapped());
        // Also under rows of history.
        let s = assert_redraws(5, 1, b"abcdefgh\x1b[3J\r\nij\r\nkl");
        assert!(Engine::restore(5, 1, &s).term().grid()[Line(-2)].wrapped());
    }

    /// The engine fed `stream` at `cols` x `rows`, then resized to each of `sizes`.
    fn resized(cols: u16, rows: u16, stream: &[u8], sizes: &[(u16, u16)]) -> Engine {
        let mut e = engine(cols, rows, stream);
        sizes.iter().for_each(|&(c, r)| e.resize(c, r));
        e
    }

    /// `state` has exactly the one unwritable `reason`, and a fresh engine given its snapshot
    /// does not have its state (the engine draws as xterm.js does).
    #[track_caller]
    fn assert_unwritable(state: &Engine, reason: super::Unwritable) {
        assert_eq!(super::unwritable(state.term(), state.cold()), vec![reason]);
        let (cols, rows) = (state.term().columns() as u16, state.term().screen_lines() as u16);
        let back = Engine::restore(cols, rows, &snap(state));
        assert_ne!(canonical::dump(&back), canonical::dump(state), "{reason:?}: the snapshot rebuilt it after all");
    }

    #[test]
    fn what_a_snapshot_cannot_write_is_named() {
        use super::Unwritable::*;
        // Nothing, for what the tests above rebuild.
        // (A wide char's second half in the last cell is not a null cell that keeps a pen.)
        let wide_last = "abc\x1b[31m日".as_bytes().to_vec();
        // (A saved cursor below the main screen is written, `save_ahead`.)
        let mut below: Vec<u8> = (0..10).flat_map(|n| format!("line {n}\r\n").into_bytes()).collect();
        below.extend_from_slice(b"\x1b[3;1H0123456789\x1b7\x1b[3J\x1b[3;1H\r\na\r\nb\r\nc");
        for (cols, rows, stream) in [(120, 30, torture()), (5, 1, b"abcdefgh\x1b[3J".to_vec()), (10, 3, b"0123456789\x1b7\x1b[H".to_vec()), (5, 1, wide_last), (10, 3, below)] {
            let e = engine(cols, rows, &stream);
            assert_eq!(super::unwritable(e.term(), e.cold()), vec![], "{:?}", String::from_utf8_lossy(&stream[..stream.len().min(40)]));
        }
        // The alternate buffer, empty, keeps the length it had when the rows shrink: it then holds
        // rows above its screen.
        let mut e = resized(10, 6, b"x", &[(10, 3)]);
        e.feed(b"\x1b[?1049h1\r\n2\r\n3\r\n4\r\n5\r\n6");
        assert_unwritable(&e, AltHistory);
        // A saved cursor below the alternate screen, below xterm.js's scrollback, or past the
        // right edge.
        assert_unwritable(&resized(10, 6, b"\x1b[?1049h\x1b[5;3H\x1b7\x1b[H", &[(10, 2)]), SavedOffScreen);
        assert_unwritable(&engine(10, 3, format!("{}\x1b[3;1H\x1b7\x1b[3J", "\n".repeat(12_000)).as_bytes()), SavedOffScreen);
        // (The alternate buffer's saved column is not clamped while it is not shown.)
        let mut e = resized(10, 3, b"\x1b[?1049h\x1b[1;9H\x1b7\x1b[?1049l", &[(5, 3)]);
        e.feed(b"\x1b[?1049h");
        assert_eq!(e.term().grid().saved_cursor.point.column.0, 8);
        assert_unwritable(&e, SavedOffScreen);
        // A wide char cut from its second half: the alternate screen does not reflow.
        assert_unwritable(&resized(4, 3, "\x1b[?1049hab日".as_bytes(), &[(3, 3)]), ReflowOnlyCell);
        // A pending wrap over a cell erased since (EL 1 reaches the last cell).
        assert_unwritable(&engine(10, 3, b"0123456789\x1b[1K"), PendingWrapOverErased);
        // A wide char that did not fit left a null cell with its pen, then RI moved that row to
        // the bottom: written by RI (`last_cell_by_ri`), but not where the last row continues the
        // first.
        let s = assert_redraws(4, 3, "\r\nabc\x1b[31m日\x1b[0m\x1b[H\x1bM\x1b[H".as_bytes());
        assert!(String::from_utf8_lossy(&s).contains("\x1b[H\x1bM"), "{s:?}");
        assert_redraws(4, 3, "top\r\nmid\r\nabc\x1b[31m日\x1b[0m\x1b[H\x1bM\x1b[Htop\x1b[2;1Hmid".as_bytes());
        // Where the last row continues the first, xterm.js's print-run end makes it (the review's
        // construction), also on a screen of one row.
        assert_redraws(10, 2, "0123456789abcdefghi\x1b[31m日\x1b[0m\x1b[H\x1bM\x1b[1;1H".as_bytes());
        assert_redraws(6, 1, "\x1b[1;5H\x1b[31m日\x1b[1;5Hx\x1b[0mab".as_bytes());
        // Not after a wide char's second half, which written again would take the last column.
        assert_unwritable(&engine(6, 1, "\x1b[1;5H\x1b[31m日\x1b[1;5Hx\x1b[0m\x1b[1;4H本".as_bytes()), PenNullInTheLastCell);
        // A second half without its first, ICH made, after a wide char's spacer: written again,
        // that one would be destroyed.
        assert_unwritable(&engine(10, 2, "abc日\x1b[1;5H\x1b[@\x1b[1;3H本".as_bytes()), LoneSecondHalf);
        // A link whose only line marker went with SU (P13): the cells it wrapped onto keep its
        // url id. The snapshot writes them without a link.
        let e = engine(4, 3, b"\x1b]8;;http://e/1\x1b\\abcde\x1b]8;;\x1b\\\x1b[S");
        assert_unwritable(&e, DeadLink);
        assert!(!String::from_utf8_lossy(&snap(&e)).contains("\x1b]8;;http"), "written without the link");
    }

    #[test]
    fn a_saved_cursor_past_the_right_edge_is_saved_at_it() {
        // The review's C1: the hidden alternate buffer keeps its saved column unclamped across a
        // resize, a wrap pending there; shown again, its snapshot indexed the row past its end.
        let mut e = resized(20, 3, b"\x1b[?1049h\x1b[1;20Hx\x1b7\x1b[?1049l", &[(10, 3)]);
        e.feed(b"\x1b[?1049h");
        let saved = &e.term().grid().saved_cursor;
        assert!(saved.point.column.0 >= 10 && saved.input_needs_wrap, "{:?}", saved.point);
        let s = snap(&e);
        assert_eq!(super::audit(&s), Ok(()));
        assert_eq!(super::unwritable(e.term(), e.cold()), vec![super::Unwritable::SavedOffScreen]);
        // Saved at the edge, where DECRC puts it either way (xterm.js's `_restrictCursor`).
        assert!(String::from_utf8_lossy(&s).contains("\x1b[1;10H \x1b7"), "{:?}", String::from_utf8_lossy(&s));
        let b = Engine::restore(10, 3, &s);
        assert!(snap(&b) == s, "the round trip differs");
        let (mut e, mut b) = (e, b);
        e.feed(b"\x1b8Y");
        b.feed(b"\x1b8Y");
        assert_eq!(canonical::dump(&b).lines().filter(|l| l.starts_with("line ") || l.starts_with("cursor")).collect::<Vec<_>>(), canonical::dump(&e).lines().filter(|l| l.starts_with("line ") || l.starts_with("cursor")).collect::<Vec<_>>());
        // Not a wrap pending: the same, without the print.
        let mut e = resized(20, 3, b"\x1b[?1049h\x1b[1;18H\x1b7\x1b[?1049l", &[(10, 3)]);
        e.feed(b"\x1b[?1049h");
        assert_eq!(super::audit(&snap(&e)), Ok(()));
    }

    #[test]
    fn a_link_xterm_js_dropped_stays_dead_in_the_cold_history() {
        // The review's I4: ED 2 drops the link's only line; the pen keeps its url id, and every
        // line printed after it holds it, dead. Hot or cold, its cells are written without it.
        let mut stream = b"\x1b]8;;http://e/1\x1b\\a\x1b[2J\x1b[Hb\r\n".to_vec();
        stream.extend((0..1_200).flat_map(|n| format!("line {n}\r\n").into_bytes()));
        let e = engine(80, 5, &stream);
        assert!(e.cold().line_count() > 300);
        let s = snap(&e);
        assert!(!String::from_utf8_lossy(&s).contains("http://e/1"), "a dead link is revived");
        assert_eq!(super::audit(&s), Ok(()));
        let again = snap(&Engine::restore(80, 5, &s));
        let at = s.iter().zip(&again).position(|(a, b)| a != b).unwrap_or(s.len().min(again.len()));
        assert!(again == s, "the round trip differs at {at}: {:?} vs {:?}", String::from_utf8_lossy(&s[at.saturating_sub(40)..(at + 80).min(s.len())]), String::from_utf8_lossy(&again[at.saturating_sub(40)..(at + 80).min(again.len())]));
        // A live one in the cold history is still written.
        let mut stream = b"\x1b]8;;http://e/2\x1b\\a\x1b]8;;\x1b\\\r\n".to_vec();
        stream.extend((0..1_200).flat_map(|n| format!("line {n}\r\n").into_bytes()));
        let e = engine(80, 5, &stream);
        assert!(String::from_utf8_lossy(&snap(&e)).starts_with("\x1b]8;;http://e/2\x1b\\a"), "{:?}", String::from_utf8_lossy(&snap(&e)[..40]));
    }

    /// The engine fed `stream`, and one rebuilt from its snapshot, are the same once both are fed
    /// `then` too: state their dumps do not show is carried (the fuzzers' continuation check).
    #[track_caller]
    fn assert_continues(cols: u16, rows: u16, stream: &[u8], then: &[u8]) {
        let mut a = engine(cols, rows, stream);
        let s = snap(&a);
        let mut b = Engine::restore(cols, rows, &s);
        assert_eq!(canonical::dump(&b), canonical::dump(&a), "before: {:?}", String::from_utf8_lossy(&s));
        a.feed(then);
        b.feed(then);
        assert_eq!(canonical::dump(&b), canonical::dump(&a), "after {:?}: {:?}", String::from_utf8_lossy(then), String::from_utf8_lossy(&s));
        assert_eq!(super::audit(&s), Ok(()));
    }

    #[test]
    fn x_past_a_pending_wrap_is_carried() {
        // P23: a zero-width char that joins nothing, at a pending wrap, takes xterm.js's x to
        // cols + 1; saved there (the writable part of SavedOffScreen), in the cursor, and saved
        // in the alternate buffer.
        assert_continues(10, 3, "0123456789\x1b[m\u{301}\x1b7\x1b[2;1H".as_bytes(), "\x1b8\u{301}Z".as_bytes());
        assert_continues(10, 3, "0123456789\x1b[m\u{301}".as_bytes(), "\u{301}Z".as_bytes());
        assert_continues(10, 3, "\x1b[?1049h0123456789\x1b[m\u{301}\x1b7\x1b[?1049l".as_bytes(), "\x1b[?1049h\x1b8\u{301}Z".as_bytes());
        let e = engine(10, 3, "0123456789\x1b[m\u{301}\x1b7\x1b[2;1H".as_bytes());
        assert_eq!(super::unwritable(e.term(), e.cold()), vec![]);
        // The main buffer's scroll region under the alternate screen, which leaving it shows.
        assert_continues(10, 5, b"\x1b[2;4r\x1b[?1049h", b"\x1b[?1049l\x1b[4;1H\n\nX");
    }

    #[test]
    fn the_alternate_buffers_saved_cursor_keeps_its_column_across_a_resize() {
        // xterm.js's `savedX` is a number: saved at a pending wrap at 10 columns it is 10 (or 11,
        // P23), and the empty alternate buffer keeps it across a resize to 20. The snapshot wrote
        // it as `savedX == cols` at the new width, 20 (reflow fuzz seeds 1226, 1249, 1750, found
        // by the continuation check after resizes).
        for (stream, x) in [("\x1b[?1049h0123456789\x1b7\x1b[?1049l", 10), ("\x1b[?1049h0123456789\x1b[m\u{301}\x1b7\x1b[?1049l", 11)] {
            let mut a = engine(10, 3, stream.as_bytes());
            a.resize(20, 3);
            let s = snap(&a);
            let mut b = Engine::restore(20, 3, &s);
            assert_eq!(canonical::dump(&b), canonical::dump(&a), "before: {:?}", String::from_utf8_lossy(&s));
            for e in [&mut a, &mut b] {
                e.feed(b"\x1b[?1049h\x1b8Y");
            }
            assert_eq!(a.cursor_report(), (1, x + 2), "{stream:?}: DECRC goes back to x = savedX, then Y");
            assert_eq!(canonical::dump(&b), canonical::dump(&a), "{stream:?}: {:?}", String::from_utf8_lossy(&s));
            assert_eq!(super::audit(&s), Ok(()));
        }
    }

    #[test]
    fn dead_links_are_made_dead_again() {
        // The review's construction: a link opened in the alternate buffer dies on `?1049l`, and
        // the pen keeps its url id. ED 2 drops the link's only line; b and c keep it, dead.
        let stream = b"\x1b]8;;http://e/1\x1b\\a\x1b[2J\x1b[Hbc\x1b]8;;\x1b\\d\r\nxy\x1b]8;;http://e/1\x1b\\z\x1b]8;;\x1b\\";
        let s = assert_redraws(10, 3, stream);
        assert!(String::from_utf8_lossy(&s).contains("\x1b[?1049h\x1b]8;;about:blank"), "{:?}", String::from_utf8_lossy(&s));
        let e = engine(10, 3, stream);
        assert_eq!(super::unwritable(e.term(), e.cold()), vec![]);
        assert!(canonical::dump(&e).contains("62|1|1|d|d|||?"), "b is dead");
        // Also in the history, and with the saved cursor written after the rows.
        let mut long = b"\x1b]8;;http://e/2\x1b\\q\x1b[2J\x1b[Hr\x1b]8;;\x1b\\\r\n".to_vec();
        long.extend((0..20).flat_map(|n| format!("{n}\r\n").into_bytes()));
        long.extend_from_slice(b"\x1b[2;3H\x1b7\x1b[H");
        assert_redraws(10, 3, &long);
        // In the pen: made dead as the saved cursor is saved, and the cells printed next keep it.
        for stream in [&b"\x1b]8;;http://e/1\x1b\\a\x1b[2J\x1b[Hb"[..], b"\x1b[31m\x1b]8;;http://e/1\x1b\\a\x1b[2J\x1b[2;4H\x1b7\x1b[H\x1b[4mb\x1b[24m"] {
            let e = engine(10, 3, stream);
            assert_eq!(super::unwritable(e.term(), e.cold()), vec![]);
            assert_continues(10, 3, stream, b"cd\x1b8e");
        }
    }

    #[test]
    fn tab_stops_the_alternate_saved_cursor_protection_and_x10_are_carried() {
        // The review's I6: tab stops (P22's accessor), here 5 and 13 only.
        assert_continues(20, 3, b"\x1b[3g\x1b[5G\x1bH\x1b[13G\x1bH\r", b"\tX\tY\r\n\tZ");
        // Both buffers' own stops.
        assert_continues(20, 3, b"\x1b[3g\x1b[7G\x1bH\x1b[?1049h\x1b[3g\x1b[3G\x1bH\r", b"\tX\x1b[?1049l\r\tY");
        // The alternate buffer's saved cursor, its pen and mapping, kept across `?1049l`.
        assert_continues(10, 3, b"\x1b[?1049h\x1b[2;5H\x1b[31m\x1b(0\x1b7\x1b[?1049l\x1b(B\x1b[m", b"\x1b[?1049h\x1b8qX");
        assert_continues(10, 3, b"\x1b[?1049h\x1b[1;10Hx\x1b7\x1b[?1049l", b"\x1b[?1049h\x1b8Y");
        // DECSCA (P21): protected cells survive DECSED / DECSEL, and the pen keeps protecting.
        assert_continues(10, 3, b"ab\x1b[1\"qcd\x1b[0\"qef\r\n\x1b[1\"qg", b"h\x1b[?2J\x1b[H\x1b[?K");
        // X10 mouse (`?9h`).
        let s = assert_round_trip(10, 3, b"\x1b[?9h");
        assert!(String::from_utf8_lossy(&s).contains("\x1b[?9h"), "{s:?}");
        assert!(canonical::dump(&Engine::restore(10, 3, &s)).contains("mouse=x10"));
        // A national set (P22), designated by its final byte.
        assert_continues(10, 3, b"\x1b(A\x1b)K\x1b7\x1b[2;2H", b"#{\x0e#{\x0f\x1b8#");
    }

    #[test]
    fn the_pen_s_hidden_parts_are_carried() {
        // An underline colour without an underline (SGR 58 alone): SGR 4 shows it.
        assert_continues(10, 3, b"ab\x1b[58;2;9;9;9m", b"\x1b[4mX");
        assert_continues(10, 3, b"ab\x1b]8;;http://e/1\x1b\\\x1b[58;5;3m", b"\x1b[4mX");
        // The saved pen's `HAS_EXTENDED`, saved with a link open: DECRC restores it, so a link
        // opened since shows in what is printed after.
        assert_continues(10, 3, b"\x1b]8;;http://e/1\x1b\\\x1b7\x1b]8;;\x1b\\\x1b[2;2H", b"\x1b]8;;http://e/2\x1b\\\x1b8X");
        // G2 and G3 (the review's I6): designated, they make DECSC save the sets.
        let s = assert_round_trip(10, 3, b"\x1b*0\x1b+0\x1b7\x1b[2;2H");
        assert!(String::from_utf8_lossy(&s).contains("\x1b*0\x1b+0"), "{s:?}");
        assert_continues(10, 3, b"\x1b*0\x1b7\x1b*B\x1b[2;2H", b"\x1b8X");
        // The mapping DECSC saved (only the one in use), and one in use DECRC made, not the
        // active set's.
        assert_continues(10, 3, b"\x1b(0\x1b7\x1b(B\x1b[2;2H", b"\x1b8qX");
        assert_continues(10, 3, b"\x1b(0\x1b7\x1b(B\x1b8\x1b[2;2H", b"qX\x0eq\x0fq");
        assert_continues(10, 3, b"\x1b)0\x0e\x1b7\x1b)B\x1b8\x1b[31m\x1b[2;2H", b"qX\x0fq\x0eq");
        // A link the pen holds without `HAS_EXTENDED` (DECRC of a pen saved without a link): an
        // SGR that updates the bit shows it.
        assert_continues(10, 3, b"ab\x1b[31m\x1b7\x1b]8;;http://e/3\x1b\\\x1b8\x1b[2;4H", b"\x1b[4mX");
    }

    #[test]
    fn an_unset_cursor_style_writes_no_decscusr() {
        let s = snap(&engine(10, 3, b"x"));
        assert!(!s.windows(2).any(|w| w == b" q"), "{s:?}");
        let s = snap(&engine(10, 3, b"x\x1b[3 q"));
        assert!(s.windows(5).any(|w| w == b"\x1b[3 q"), "{s:?}");
        let s = snap(&engine(10, 3, b"x\x1b[6 q"));
        assert!(s.windows(5).any(|w| w == b"\x1b[6 q"), "{s:?}");
    }

    #[test]
    fn pending_wrap_is_restored() {
        assert_snap(4, 3, b"abcd", b"abcd\r\n\r\n\x1b[1;4Hd");
        let e = Engine::restore(4, 3, &snap(&engine(4, 3, b"abcd")));
        assert!(e.term().grid().cursor.input_needs_wrap);
        assert_eq!(e.cursor_report(), (1, 5));
        // With its pen and its link, which stay current (the application left them set).
        assert_snap(
            4,
            3,
            b"abc\x1b]8;;u\x1b\\\x1b[1md",
            b"abc\x1b[0;1m\x1b]8;;u\x1b\\d\x1b]8;;\x1b\\\x1b[0m\r\n\r\n\x1b[1;4H\x1b[0;1m\x1b]8;;u\x1b\\d",
        );
    }

    #[test]
    fn origin_mode_cursor_is_relative_to_the_region() {
        assert_snap(10, 5, b"\x1b[2;4r\x1b[?6h\x1b[2;3H", b"\r\n\r\n\r\n\r\n\x1b[2;4r\x1b[?6h\x1b[2;3H");
        let e = Engine::restore(10, 5, &snap(&engine(10, 5, b"\x1b[2;4r\x1b[?6h\x1b[2;3H")));
        assert_eq!(e.cursor_report(), (3, 3));
        assert!(e.mode().contains(TermMode::ORIGIN));
    }

    #[test]
    fn a_link_spanning_rows_is_reopened() {
        assert_snap(
            4,
            3,
            b"\x1b]8;;http://x\x1b\\abcdef\x1b]8;;\x1b\\",
            b"\x1b]8;;http://x\x1b\\abcd\x1b]8;;\x1b\\\x1b]8;;http://x\x1b\\ef\x1b]8;;\x1b\\\r\n\x1b[2;3H",
        );
        // An id is kept.
        assert_snap(10, 2, b"\x1b]8;id=7;u\x1b\\a\x1b]8;;\x1b\\", b"\x1b]8;id=7;u\x1b\\a\x1b]8;;\x1b\\\r\n\x1b[1;2H");
    }

    #[test]
    fn state_modes_title_and_charsets_are_restored() {
        let stream = b"\x1b[?1h\x1b=\x1b[?1002h\x1b[?1006h\x1b[?1004h\x1b[?2004h\x1b[4h\x1b[20h\x1b[?7l\x1b]2;my title\x07\x1b)0\x0e\x1b[3;5H\x1b[7m\x1b7\x1b[0m\x1b[1;1H\x1b[32m";
        let s = snap(&engine(20, 5, stream));
        let e = Engine::restore(20, 5, &s);
        let want = TermMode::APP_CURSOR
            | TermMode::APP_KEYPAD
            | TermMode::MOUSE_DRAG
            | TermMode::SGR_MOUSE
            | TermMode::FOCUS_IN_OUT
            | TermMode::BRACKETED_PASTE
            | TermMode::INSERT
            | TermMode::LINE_FEED_NEW_LINE;
        assert!(e.mode().contains(want), "{:?}", e.mode());
        assert!(!e.mode().contains(TermMode::LINE_WRAP));
        assert_eq!(e.term().title(), Some("my title"));
        assert_eq!(e.term().active_charset(), CharsetIndex::G1);
        let saved = &e.term().grid().saved_cursor;
        assert_eq!((saved.point.line, saved.point.column), (Line(2), Column(4)));
        assert!(saved.template.flags.contains(Flags::INVERSE));
        assert_eq!(e.term().grid().cursor.template.fg, Color::Named(NamedColor::Green));
        assert!(snap(&engine(20, 5, b"\x1b[?9001h")).windows(8).all(|w| w != b"\x1b[?9001h"), "the engine itself ignores ?9001");
        let mut e = Engine::new(20, 5);
        e.set_win32(true);
        assert!(snap(&e).ends_with(b"\x1b[?9001h\x1b[1;1H"), "{:?}", String::from_utf8_lossy(&snap(&e)));
        // Reverse wraparound (?45), after the rows; off unless set.
        assert!(!snap(&engine(20, 5, b"ab")).windows(6).any(|w| w == b"[?45h"));
        let s = assert_redraws(20, 5, b"ab\r\ncd\x1b[?45h");
        assert!(s.ends_with(b"\x1b[?45h\x1b[2;3H"), "{:?}", String::from_utf8_lossy(&s));
        assert!(Engine::restore(20, 5, &s).term().reverse_wraparound());
    }

    #[test]
    fn a_row_is_used_up_to_its_last_printed_or_coloured_cell() {
        use alacritty_terminal::{grid::Row, term::cell::Cell};
        let written = |r: &mut Row<Cell>, x: usize| {
            r[Column(x)].c = 'x';
            r[Column(x)].flags = Flags::WRITTEN;
        };
        // Past the last cell touched (`occ`), the cells are as the last one: blank here.
        let mut r = Row::<Cell>::new(20);
        assert_eq!(super::used_len(&r), 0);
        written(&mut r, 11);
        assert_eq!((super::used_len(&r), r.occ()), (12, 12));
        written(&mut r, 2);
        assert_eq!(super::used_len(&r), 12);
        // A row reset to a coloured background holds no cell it touched, yet every cell has the
        // background (an erase scrolled it in): all of it is used.
        let blue = Cell { bg: Color::Named(NamedColor::Blue), ..Cell::default() };
        r.reset(&blue);
        assert_eq!((super::used_len(&r), r.occ()), (20, 0));
        // A wide char's placeholder at the row's end is not printed.
        let mut r = Row::<Cell>::new(9);
        written(&mut r, 0);
        r[Column(8)].flags = Flags::WRITTEN | Flags::LEADING_WIDE_CHAR_SPACER;
        assert_eq!(super::used_len(&r), 1);
        r[Column(8)].bg = Color::Named(NamedColor::Red);
        assert_eq!(super::used_len(&r), 9);
    }

    #[test]
    fn a_tab_over_a_written_space_is_still_a_space() {
        // alacritty marks the cell a tab starts from with '\t'.
        assert_snap(10, 2, b" x\r\t", b" x\r\n\x1b[1;9H");
    }

    #[test]
    fn the_alternate_screen_starts_with_the_default_background() {
        // The application entered it with a coloured pen, then cleared it with the default one.
        let s = assert_round_trip(10, 3, b"main\x1b[44m\x1b[?1049h\x1b[0m\x1b[2Jalt");
        let b = Engine::restore(10, 3, &s);
        assert_eq!(b.term().grid()[Line(2)][Column(9)].bg, Color::Named(NamedColor::Background));
        assert_eq!(b.term().main_grid().cursor.template.bg, Color::Named(NamedColor::Blue));
    }

    #[test]
    fn a_line_the_cold_part_holds_only_the_start_of_continues_with_its_pen() {
        use alacritty_terminal::grid::Row;
        let mut start = Row::<alacritty_terminal::term::cell::Cell>::new(4);
        for x in 0..4 {
            start[Column(x)].c = 'r';
            start[Column(x)].fg = Color::Named(NamedColor::Red);
            start[Column(x)].flags = Flags::WRITTEN;
        }
        let mut cold = super::Cold::default();
        cold.set_max_lines(10);
        cold.push_row(&start, true);
        let e = engine(4, 2, b"d");
        let mut out = Vec::new();
        super::write(e.term(), &cold, false, &mut out);
        assert_eq!(String::from_utf8_lossy(&out), "\x1b[0;31mrrrr\x1b[0md\r\n\x1b[1;2H");
    }

    #[test]
    fn hidden_cursor_and_its_pen_come_last() {
        assert_snap(10, 2, b"\x1b[31mab\x1b[?25l", b"\x1b[0;31mab\x1b[0m\r\n\x1b[1;3H\x1b[0;31m\x1b[?25l");
    }

    #[test]
    fn no_query_is_written() {
        let mut streams = vec![torture(), b"\x1b[6n\x1b[c\x1b[?u\x1b[?2004$p\x1b[5n".to_vec()];
        let mut alt = torture();
        alt.extend_from_slice(b"\x1b[?1049h\x1b[>1u\x1b[?u");
        streams.push(alt);
        // Queries and C1 controls inside strings the engine keeps (a title, a link).
        streams.push("\x1b]2;ok\u{9c}\u{9b}6n\u{9b}c\x07\x1b]8;id=\u{9b}c;http://x/\u{9d}52;c;SGk=\u{9c}\u{9b}5n\x1b\\link\x1b]8;;\x1b\\".as_bytes().to_vec());
        for stream in streams {
            let s = snap(&engine(120, 30, &stream));
            let mut queries = Vec::new();
            // As xterm.js reads it: the 8-bit forms too.
            Scanner::with_c1().scan(&s, |_, ev| queries.push(ev));
            assert!(queries.iter().all(|q| !matches!(q, VtEvent::Query(_))), "{queries:?}");
            assert!(!s.windows(3).any(|w| w == b"[6n" || w == b"[5n"), "no DSR either");
            assert_eq!(super::audit(&s), Ok(()));
        }
    }

    #[test]
    fn osc_strings_are_written_without_control_characters() {
        // The review's cases: a title that would clear the screen, a URI that would print a stray
        // Z on every row of the link, one that would set the clipboard (OSC 52), and an id.
        for stream in [
            "line1\r\nline2\x1b]2;ok\u{9c}\u{9b}2J\x07",
            "\x1b]8;;http://x/\u{9c}Z\x1b\\abcdefghijklmn\x1b]8;;\x1b\\",
            "\x1b]8;;http://e/\u{9d}52;c;SGk=\x1b\\ab\x1b]8;;\x1b\\c",
            "\x1b]8;id=a\u{9b}2J;http://e/\x1b\\ab\x1b]8;;\x1b\\",
        ] {
            let s = snap(&engine(10, 3, stream.as_bytes()));
            assert_eq!(super::audit(&s), Ok(()), "{stream:?}");
            let text = String::from_utf8(s).unwrap();
            assert!(!text.contains(|c| ('\u{80}'..='\u{9f}').contains(&c)), "{text:?}");
        }
        // The rest of the string is written as the engine holds it (C0 and DEL go too).
        let e = engine(10, 3, "\x1b]2;t\u{7f}i\x01tle ✓\x07".as_bytes());
        let want: String = e.term().title().unwrap().chars().filter(|&c| c >= ' ' && !('\x7f'..='\u{9f}').contains(&c)).collect();
        assert!(want.starts_with('t') && want.ends_with("✓"), "{want:?}");
        let s = String::from_utf8(snap(&e)).unwrap();
        assert!(s.contains(&format!("\x1b]2;{want}\x07")), "{s:?}");
    }

    #[test]
    fn an_explicit_link_id_is_kept_whatever_it_is() {
        // Only the ids alacritty generates ("<n>_alacritty", for links without one) are left out.
        assert_snap(
            10,
            2,
            b"\x1b]8;id=x_alacritty;http://e/1\x1b\\ab\x1b]8;;\x1b\\",
            b"\x1b]8;id=x_alacritty;http://e/1\x1b\\ab\x1b]8;;\x1b\\\r\n\x1b[1;3H",
        );
    }

    #[test]
    fn the_audit_rejects_what_a_snapshot_never_writes() {
        for ok in ["ab\r\n\x1b[0;1;38;2;1;2;3;4:3m日\x1b[2;3H\x1b[5C\x1b[D\x1b[2X\x1b[K\x1b[M\x1b[2J\x1b[3J\x1b[3;20r","\x1b7\x1b=\x1b(0\x1b)B\x0e\x0f\x1b[?1049h\x1b[?25l\x1b[4h\x1b[20l\x1b[3 q", "\x1b]2;title ✓\x07\x1b]8;id=k;http://x/;y\x1b\\"] {
            assert_eq!(super::audit(ok.as_bytes()), Ok(()), "{ok:?}");
        }
        for bad in [
            "\x1b[6n",
            "\x1b[c",
            "\x1b[?u",
            "\x1b[?2004$p",
            "\x1b[18t",
            "\x1b[2S",
            "\x1b[1J",
            "\x1b]52;c;SGk=\x07",
            "\x1b]2;a\u{9c}b\x07",
            "\x1b]4;1;?\x07",
            "\x1bP1$r\x1b\\",
            "\x1b_apc\x1b\\",
            "\x1bc",
            "\u{9b}2J",
            "a\u{85}b",
            "\x07",
            "\x1b]2;unterminated",
        ] {
            assert!(super::audit(bad.as_bytes()).is_err(), "{bad:?} passed");
        }
    }

    /// A finding next to multi-byte text (a character straddling where an excerpt would be cut)
    /// is reported without a panic, and the report holds none of the snapshot's text.
    #[test]
    fn an_audit_report_never_panics_and_never_quotes_the_screen() {
        for pad in 0..30 {
            let bad = format!("\x1b[6n{}é secret-text ünïcödé ✳✳✳", "a".repeat(pad));
            let err = std::panic::catch_unwind(|| super::audit(bad.as_bytes())).unwrap_or_else(|_| panic!("the audit panicked with {pad} bytes of padding"));
            let err = err.expect_err("a query passed");
            assert!(err.ends_with("at byte 0"), "{err}");
            for piece in ["aaa", "secret", "é", "✳", "\x1b"] {
                assert!(!err.contains(piece), "the report quotes the screen: {err}");
            }
        }
        let err = super::audit(&[b'o', b'k', 0xff, b's', b'e', b'c']).unwrap_err();
        assert_eq!(err, "not UTF-8 from byte 2");
    }

    #[test]
    #[ignore = "perf: run in release with --ignored"]
    fn snapshot_of_10k_flood_lines_is_under_1_1_mb_and_builds_in_under_8_ms() {
        let mut e = Engine::new(120, 30);
        let mut rng = 1u64;
        for n in 0..10_030 {
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let len = 40 + (rng >> 33) as usize % 70;
            let text: String = (0..len).map(|i| (b'!' + ((rng >> (i % 50)) as u8 % 90)) as char).collect();
            e.feed(format!("\x1b[3{}m{n:05}\x1b[0m {text}\r\n", n % 8).as_bytes());
        }
        let mut out = Vec::new();
        let t0 = std::time::Instant::now();
        e.snapshot(&mut out);
        let took = t0.elapsed();
        let lines = e.cold().line_count() + e.term().grid().history_size() + e.term().screen_lines();
        println!("snapshot: {} bytes, {lines} lines, built in {:.2} ms", out.len(), took.as_secs_f64() * 1e3);
        assert!(out.len() < 1_100_000, "{} bytes", out.len());
        assert!(took.as_millis() < 8, "{took:?}");
    }
}
