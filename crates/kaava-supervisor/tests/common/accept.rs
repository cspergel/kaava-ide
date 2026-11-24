//! Per-difference acceptance for the fuzzers that draw a snapshot into a reference xterm.js
//! (`tests/snapshot_differential.rs`, `tests/reflow_fuzz.rs`): a reason `snapshot::unwritable`
//! names explains only the cells and fields it predicts (`snapshot::Spot`). Every other difference
//! between the reference's dump and the drawn one is unexplained, and a reason that hides no
//! difference is named wrongly.
#![allow(dead_code)]
use kaava_supervisor::engine::snapshot::{Spot, Unwritable};

/// The field names of a dump's cell (`chars|width|written|fg|bg|flags|ulc|link`).
const FIELDS: [&str; 8] = ["chars", "width", "written", "fg", "bg", "flags", "ulc", "link"];

/// A canonical dump: its rows (`isWrapped`, cells, each split into its fields), the screen's rows,
/// and the state lines.
struct Dump {
    lines: Vec<(u8, Vec<Vec<String>>)>,
    rows: usize,
    state: Vec<Vec<String>>,
}

fn parse(dump: &str) -> Dump {
    let (mut lines, mut state, mut rows) = (Vec::new(), Vec::new(), 0);
    for l in dump.lines() {
        if let Some(rest) = l.strip_prefix("line ") {
            let mut cells = Vec::new();
            for tok in rest[2..].split(' ') {
                let (cell, n) = tok.rsplit_once('*').and_then(|(c, n)| Some((c, n.parse::<usize>().ok()?))).unwrap_or((tok, 1));
                let fields: Vec<String> = cell.split('|').map(str::to_string).collect();
                cells.extend(std::iter::repeat_n(fields, n));
            }
            lines.push((rest.as_bytes()[0], cells));
        } else if let Some(size) = l.strip_prefix("size ") {
            rows = size.split(' ').nth(1).and_then(|r| r.parse().ok()).unwrap_or(0);
        } else if !l.is_empty() {
            state.push(l.split(' ').map(str::to_string).collect());
        }
    }
    Dump { lines, rows, state }
}

/// What a comparison found: the differences no reason predicts, and the reasons named that
/// predict none of the differences there are.
#[derive(Debug, Default)]
pub struct Verdict {
    pub unexplained: Vec<String>,
    pub idle: Vec<Unwritable>,
}

/// What the continuation check feeds neither terminal, with why: each shows state the engine holds
/// and the snapshot cannot write yet. `(sequence, why)`.
pub const CONTINUATION_GAPS: &[(&[u8], &str)] = &[(
    b"\x1b[?1049l",
    "the main buffer's saved cursor under an alternate screen entered by ?47h / ?1047h (which save nothing), which ?1049l restores: the snapshot enters by ?1049h, saving the main cursor there",
)];

/// `then` without the sequences of [`CONTINUATION_GAPS`].
pub fn without_gaps(then: &[u8]) -> Vec<u8> {
    let mut out = then.to_vec();
    for (gap, _) in CONTINUATION_GAPS {
        while let Some(at) = out.windows(gap.len()).position(|w| w == *gap) {
            out.drain(at..at + gap.len());
        }
    }
    out
}

/// The spot the continuation check masks for `e`: where the state holds a link (in a cell of
/// either grid, the cold history or the pen), which cells share one xterm.js link is not written
/// (each run of a link is opened anew), so after what follows they can die apart
/// ([`Spot::LinkLiveness`]).
pub fn continuation_spots(e: &kaava_supervisor::engine::Engine) -> Vec<(Unwritable, Vec<Spot>)> {
    use alacritty_terminal::{grid::Dimensions, index::Line};
    let term = e.term();
    let linked = [term.grid(), term.main_grid()].iter().any(|g| (-(g.history_size() as i32)..g.screen_lines() as i32).any(|y| g[Line(y)][..].iter().any(|c| c.hyperlink().is_some())));
    if linked || term.xterm_pen().0.link.is_some() || !e.cold().url_ids().is_empty() {
        vec![(Unwritable::DeadLink, vec![Spot::LinkLiveness])]
    } else {
        Vec::new()
    }
}

/// State the engine holds, no dump shows, and the snapshot cannot write yet, which explains a
/// difference after the continuation (and only there), with why:
/// - `HiddenPen`: the pen holds a link or an underline style without `HAS_EXTENDED`, or an
///   underline without it, where the snapshot cannot restore it by DECRC (the saved pen is not the
///   one in use): only `?1047` and a DECSC/DECRC in the alternate buffer would make it;
/// - `SavedAbove`: the saved line is above the screen (xterm.js's absolute `savedY`), which DECRC
///   clamps to the first row; ED 3 then moves the screen under it (the snapshot saves it on the
///   first row).
/// - `AltTail`: an alternate screen narrowed keeps its rows' cells past the width;
/// - `AltSavedOffScreen`: the alternate buffer's saved cursor, while the main one is shown, past
///   the right edge or below the screen (a resize leaves it there);
/// - `AltMaxLength`: the alternate buffer keeps more lines than its rows (a resize made its
///   `maxLength`), so a line scrolled off its top stays as history;
/// - `ColdReflow` (`resized`: the stream had resizes): the rows the engine counts its cold history
///   at, at the width, can differ from xterm.js's reflowed history (Risk 5), which ED 3 then moves
///   the saved cursor by.
pub fn hidden_state(e: &kaava_supervisor::engine::Engine, resized: bool) -> Option<&'static str> {
    let term = e.term();
    let (pen, _) = term.xterm_pen();
    if !pen.has_extended && (pen.link.is_some() || pen.style != 0 || pen.underline) {
        return Some("HiddenPen");
    }
    if term.grid().saved_cursor.point.line.0 < 0 {
        return Some("SavedAbove");
    }
    if resized && !e.cold().is_empty() {
        return Some("ColdReflow");
    }
    // The cells past the width an alternate screen keeps when narrowed (P7), which EL 1 and
    // `replaceCells` at a pending wrap reach: no VT sequence writes past the last column.
    use alacritty_terminal::{grid::Dimensions, index::Line};
    let g = term.grid();
    let tail = (-(g.history_size() as i32)..g.screen_lines() as i32).any(|y| g[Line(y)][..].len() > g.columns());
    if resized && term.mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN) && tail {
        return Some("AltTail");
    }
    let alt = term.mode().contains(alacritty_terminal::term::TermMode::ALT_SCREEN);
    // The alternate buffer's saved cursor while the main one is shown: xterm.js keeps its `savedX`
    // and `savedY` as they are across a resize, past the right edge or below the screen, where
    // `?1049h` CUP DECSC (the snapshot's way to it) cannot put them (`savedX == cols + 1` is
    // written).
    let a = term.alt_grid();
    let s = &a.saved_cursor;
    let over = s.input_needs_wrap && term.xterm_saved_overflow()[1];
    let saved_x = s.point.column.0 + usize::from(s.input_needs_wrap) + usize::from(over);
    if resized && !alt && (saved_x > g.columns() + 1 || s.point.line.0 >= g.screen_lines() as i32) {
        return Some("AltSavedOffScreen");
    }
    // The alternate buffer's `maxLength` (P26) is more than its rows: xterm.js never shrinks it
    // while the buffer is empty, so a line scrolled off the alternate screen's top stays as its
    // history (and its absolute `savedY` with it); a fresh terminal's is the rows, and drops it.
    // Only a resize makes it, and the history it then grows is `AltHistory`.
    if resized && term.xterm_alt_max_length() > g.screen_lines() {
        return Some("AltMaxLength");
    }
    None
}

/// Compares the reference's dump with the one of the snapshot drawn, bottom-aligned, outside the
/// spots of `reasons` (`snapshot::unwritable_where`); `whole`: the line counts too.
pub fn explain(reference: &str, drawn: &str, reasons: &[(Unwritable, Vec<Spot>)], whole: bool) -> Verdict {
    let (a, b) = (parse(reference), parse(drawn));
    let mut used = vec![false; reasons.len()];
    let mut unexplained = Vec::new();
    // The first reason whose spots cover a difference, marked used; `false` if none does.
    let mut cover = |covers: &dyn Fn(&Spot) -> bool| -> bool {
        let mut hit = false;
        for (i, (_, spots)) in reasons.iter().enumerate() {
            if spots.iter().any(covers) {
                used[i] = true;
                hit = true;
            }
        }
        hit
    };
    if whole && a.lines.len() != b.lines.len() && !cover(&|s| matches!(s, Spot::History | Spot::Above { .. })) {
        unexplained.push(format!("{} lines in the reference, {} drawn", a.lines.len(), b.lines.len()));
    }
    for k in 1..=a.lines.len().min(b.lines.len()) {
        let ((wa, ca), (wb, cb)) = (&a.lines[a.lines.len() - k], &b.lines[b.lines.len() - k]);
        let history = k > a.rows;
        let mut shown = false;
        let mut report = |what: String, unexplained: &mut Vec<String>| {
            if !shown {
                shown = true;
                unexplained.push(format!("line -{k}: {what}"));
            }
        };
        if wa != wb && !cover(&|s| match *s {
            Spot::History => history,
            Spot::Above { up } => k >= up,
            _ => false,
        }) {
            report(format!("isWrapped {} in the reference, {} drawn", *wa as char, *wb as char), &mut unexplained);
        }
        for (x, (p, q)) in ca.iter().zip(cb).enumerate() {
            for (f, (u, v)) in p.iter().zip(q).enumerate() {
                if u == v {
                    continue;
                }
                let covered = cover(&|s| match *s {
                    Spot::Cells { up, x: from, n } => up == k && (from..from + n).contains(&x),
                    Spot::History => history,
                    Spot::Above { up } => k >= up,
                    Spot::DeadLinks => f == 7 && u == "?" && v.is_empty(),
                    Spot::LinkLiveness => f == 7,
                    _ => false,
                });
                if !covered {
                    report(format!("column {x}, {}: {u:?} in the reference, {v:?} drawn", FIELDS[f]), &mut unexplained);
                }
            }
        }
    }
    for (p, q) in a.state.iter().zip(&b.state) {
        if p == q {
            continue;
        }
        let key = p[0].as_str();
        let at = match key {
            "cursor" => Some(Spot::CursorAt),
            "saved" => Some(Spot::SavedAt),
            _ => None,
        };
        let mut differs = false;
        for (i, (u, v)) in p.iter().zip(q).enumerate() {
            if u == v {
                continue;
            }
            let covered = match (at, i) {
                (Some(at), 1 | 2) => cover(&|s| *s == at),
                // The pen's link, the last of `fg|bg|flags|ulc|link`.
                (Some(_), 3) => {
                    let (lu, lv) = (u.rsplit('|').next(), v.rsplit('|').next());
                    let same_pen = u.rsplit_once('|').map(|x| x.0) == v.rsplit_once('|').map(|x| x.0);
                    same_pen && ((lu == Some("?") && lv == Some("") && cover(&|s| *s == Spot::DeadLinks)) || cover(&|s| *s == Spot::LinkLiveness))
                }
                _ => false,
            };
            differs |= !covered;
        }
        if differs || p.len() != q.len() {
            unexplained.push(format!("state: {:?} in the reference, {:?} drawn", p.join(" "), q.join(" ")));
        }
    }
    if a.state.len() != b.state.len() {
        unexplained.push("the state lines differ in number".into());
    }
    let mut idle: Vec<Unwritable> = reasons.iter().map(|r| r.0).filter(|w| !reasons.iter().zip(&used).any(|(r, u)| r.0 == *w && *u)).collect();
    idle.dedup();
    Verdict { unexplained, idle }
}
