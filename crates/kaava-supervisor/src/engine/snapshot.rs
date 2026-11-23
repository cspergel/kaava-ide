//! Screen snapshots: the engine's state as a VT stream that rebuilds it in a terminal just reset
//! (`ESC c`). This part is the row writer, shared with the cold history.
use std::io::Write as _;

use alacritty_terminal::{
    grid::Row,
    index::Column,
    term::cell::{Cell, Flags, Hyperlink},
    vte::ansi::{Color, NamedColor},
};

/// The cell flags a pen carries (the rest are layout: wide chars, wrapping, `WRITTEN`).
const PEN_FLAGS: Flags = Flags::BOLD
    .union(Flags::DIM)
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::BLINK)
    .union(Flags::INVERSE)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT)
    .union(Flags::OVERLINE);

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
    }
}

#[derive(Clone, Copy)]
enum Layer {
    Fg,
    Bg,
    Underline,
}

fn color(out: &mut Vec<u8>, c: Color, layer: Layer) {
    let extended = match layer {
        Layer::Fg => 38,
        Layer::Bg => 48,
        Layer::Underline => 58,
    };
    let _ = match c {
        Color::Named(n) if (n as usize) < 16 => {
            let n = n as usize;
            match layer {
                Layer::Fg if n < 8 => write!(out, ";{}", 30 + n),
                Layer::Fg => write!(out, ";{}", 90 + n - 8),
                Layer::Bg if n < 8 => write!(out, ";{}", 40 + n),
                Layer::Bg => write!(out, ";{}", 100 + n - 8),
                Layer::Underline => write!(out, ";58;5;{n}"),
            }
        }
        // The default colours (SGR 39 / 49 / 59): nothing, after the leading 0.
        Color::Named(_) => Ok(()),
        Color::Indexed(i) => write!(out, ";{extended};5;{i}"),
        Color::Spec(rgb) => write!(out, ";{extended};2;{};{};{}", rgb.r, rgb.g, rgb.b),
    };
}

/// An OSC 8 link as the snapshot writes it.
fn open_link(out: &mut Vec<u8>, link: &Hyperlink) {
    // alacritty names links that came without an `id` "<n>_alacritty", from a process-wide
    // counter: those are written without one (as they came), which keeps snapshots deterministic.
    let id = link.id();
    if id.ends_with("_alacritty") {
        let _ = write!(out, "\x1b]8;;{}\x1b\\", link.uri());
    } else {
        let _ = write!(out, "\x1b]8;id={id};{}\x1b\\", link.uri());
    }
}

const CLOSE_LINK: &[u8] = b"\x1b]8;;\x1b\\";

/// Writes rows: the pen and the link carry from one row to the next within a logical line.
#[derive(Default)]
pub(crate) struct Rows {
    pen: Pen,
    link: Option<Hyperlink>,
    /// The previous row continues into the next one: the next row's first cell must be printed
    /// for xterm.js to wrap into it (and mark it wrapped).
    wrapping: bool,
}

impl Rows {
    pub(crate) fn set_pen(&mut self, out: &mut Vec<u8>, pen: Pen) {
        if pen != self.pen {
            pen.write_sgr(out);
            self.pen = pen;
        }
    }

    fn set_link(&mut self, out: &mut Vec<u8>, link: Option<Hyperlink>) {
        if link != self.link {
            match &link {
                Some(l) => open_link(out, l),
                None => out.extend_from_slice(CLOSE_LINK),
            }
            self.link = link;
        }
    }

    /// The erase pen for cells of background `bg`: xterm.js's erase takes only the background.
    fn erase_pen(&self, bg: Color) -> Pen {
        Pen { bg, ..self.pen }
    }

    /// Writes one row from its first column, the cursor being there. Cells marked `WRITTEN` are
    /// printed with their pen; erased ones are skipped (CUF), or erased with their background
    /// (ECH, or EL where they run to the row's end) when it is not the default. With
    /// `continues`, the row is written through its last column, so the next print wraps.
    pub(crate) fn row(&mut self, out: &mut Vec<u8>, row: &Row<Cell>, continues: bool) {
        let cols = row.len();
        let default_bg = Color::Named(NamedColor::Background);
        let mut x = 0;
        if std::mem::take(&mut self.wrapping) && !row[Column(0)].flags.contains(Flags::WRITTEN) {
            // Wrap into the row with a printed space, then erase it again.
            self.set_link(out, None);
            out.extend_from_slice(b" \x1b[D");
            let pen = self.erase_pen(row[Column(0)].bg);
            self.set_pen(out, pen);
            out.extend_from_slice(b"\x1b[X");
        }
        while x < cols {
            let cell = &row[Column(x)];
            if cell.flags.contains(Flags::WRITTEN) {
                self.set_pen(out, Pen::of(cell));
                self.set_link(out, cell.hyperlink());
                let mut buf = [0; 4];
                // A tab stop moved over a written space leaves '\t' in it: it is still a space.
                let c = if cell.c == '\t' { ' ' } else { cell.c };
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                for &z in cell.zerowidth().unwrap_or_default() {
                    out.extend_from_slice(z.encode_utf8(&mut buf).as_bytes());
                }
                x += if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
                continue;
            }
            // A wide char that did not fit: the next row's first print wraps from here.
            if continues && x == cols - 1 && cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                break;
            }
            // A run of erased cells with one background.
            let bg = cell.bg;
            let mut end = x + 1;
            while end < cols && !row[Column(end)].flags.contains(Flags::WRITTEN) && row[Column(end)].bg == bg {
                end += 1;
            }
            if continues && end == cols && row[Column(cols - 1)].flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                end -= 1; // the spacer itself is left to the wrap, as above
            }
            let to_end = end == cols && !continues;
            if bg != default_bg {
                self.set_link(out, None);
                let pen = self.erase_pen(bg);
                self.set_pen(out, pen);
                if to_end {
                    out.extend_from_slice(b"\x1b[K");
                } else {
                    let _ = write!(out, "\x1b[{}X", end - x);
                }
            }
            if !to_end && end > x {
                let _ = write!(out, "\x1b[{}C", end - x);
            }
            x = end.max(x + 1);
            if to_end {
                break;
            }
        }
        self.set_link(out, None);
        self.wrapping = continues;
    }

    /// Ends a logical line: the default pen, then CRLF.
    pub(crate) fn end_line(&mut self, out: &mut Vec<u8>) {
        self.set_link(out, None);
        self.set_pen(out, Pen::default());
        out.extend_from_slice(b"\r\n");
    }
}
