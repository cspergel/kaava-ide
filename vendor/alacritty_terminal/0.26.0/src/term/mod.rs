//! Exports the `Term` type which is a high-level API for the Grid.

use std::ops::{Index, IndexMut, Range};
use std::sync::Arc;
use std::{cmp, mem, ptr, slice, str};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as Base64;
use bitflags::bitflags;
use log::{debug, trace};
use unicode_width::UnicodeWidthChar;

use crate::event::{Event, EventListener};
use crate::grid::{Charsets, Dimensions, Grid, GridIterator, Row, Scroll};
use crate::index::{self, Boundary, Column, Direction, Line, Point, Side};
use crate::selection::{Selection, SelectionRange, SelectionType};
use crate::term::cell::{Cell, Flags, LineLength};
use crate::term::color::Colors;
use crate::vi_mode::{ViModeCursor, ViMotion};
use crate::vte::ansi::{
    self, Attr, CharsetIndex, Color, CursorShape, CursorStyle, Handler, Hyperlink, KeyboardModes,
    KeyboardModesApplyBehavior, NamedColor, NamedMode, NamedPrivateMode, PrivateMode, Rgb,
    StandardCharset,
};

pub mod cell;
pub mod color;
pub mod search;
pub mod xterm_links;

/// Minimum number of columns.
///
/// A minimum of 2 is necessary to hold fullwidth unicode characters.
pub const MIN_COLUMNS: usize = 2;

/// Minimum number of visible lines.
pub const MIN_SCREEN_LINES: usize = 1;

/// Max size of the window title stack.
const TITLE_STACK_MAX_DEPTH: usize = 4096;

/// Default semantic escape characters.
pub const SEMANTIC_ESCAPE_CHARS: &str = ",│`|:\"' ()[]{}<>\t";

/// Max size of the keyboard modes.
const KEYBOARD_MODE_STACK_MAX_DEPTH: usize = TITLE_STACK_MAX_DEPTH;

/// Default tab interval, corresponding to terminfo `it` value.
const INITIAL_TABSTOPS: usize = 8;

/// Kaava P28: the saved cursor follows the lines scrolled into the history (P7) up to this line,
/// far above anything a scrollback holds (DECRC clamps any line above the screen to its first
/// row), so that it never overflows: 2^31 line feeds (a few seconds of `yes` when plain lines
/// are skipped, P27) used to wrap it below the screen in release builds and panic in debug ones.
const SAVED_LINE_FLOOR: i32 = i32::MIN / 2;

/// Kaava P28: `line` moved up by `rows`, no further than [`SAVED_LINE_FLOOR`].
fn saved_line_up(line: Line, rows: usize) -> Line {
    Line(cmp::max(line.0 as i64 - rows as i64, SAVED_LINE_FLOOR as i64) as i32)
}

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct TermMode: u32 {
        const NONE                    = 0;
        const SHOW_CURSOR             = 1;
        const APP_CURSOR              = 1 << 1;
        const APP_KEYPAD              = 1 << 2;
        const MOUSE_REPORT_CLICK      = 1 << 3;
        const BRACKETED_PASTE         = 1 << 4;
        const SGR_MOUSE               = 1 << 5;
        const MOUSE_MOTION            = 1 << 6;
        const LINE_WRAP               = 1 << 7;
        const LINE_FEED_NEW_LINE      = 1 << 8;
        const ORIGIN                  = 1 << 9;
        const INSERT                  = 1 << 10;
        const FOCUS_IN_OUT            = 1 << 11;
        const ALT_SCREEN              = 1 << 12;
        const MOUSE_DRAG              = 1 << 13;
        const UTF8_MOUSE              = 1 << 14;
        const ALTERNATE_SCROLL        = 1 << 15;
        const VI                      = 1 << 16;
        const URGENCY_HINTS           = 1 << 17;
        const DISAMBIGUATE_ESC_CODES  = 1 << 18;
        const REPORT_EVENT_TYPES      = 1 << 19;
        const REPORT_ALTERNATE_KEYS   = 1 << 20;
        const REPORT_ALL_KEYS_AS_ESC  = 1 << 21;
        const REPORT_ASSOCIATED_TEXT  = 1 << 22;
        /// Kaava P22: X10 mouse reporting (`?9`), xterm.js's `X10` protocol.
        const MOUSE_X10               = 1 << 23;
        const MOUSE_MODE              = Self::MOUSE_REPORT_CLICK.bits() | Self::MOUSE_MOTION.bits() | Self::MOUSE_DRAG.bits() | Self::MOUSE_X10.bits();
        const KITTY_KEYBOARD_PROTOCOL = Self::DISAMBIGUATE_ESC_CODES.bits()
                                      | Self::REPORT_EVENT_TYPES.bits()
                                      | Self::REPORT_ALTERNATE_KEYS.bits()
                                      | Self::REPORT_ALL_KEYS_AS_ESC.bits()
                                      | Self::REPORT_ASSOCIATED_TEXT.bits();
         const ANY                    = u32::MAX;
    }
}

impl From<KeyboardModes> for TermMode {
    fn from(value: KeyboardModes) -> Self {
        let mut mode = Self::empty();

        let disambiguate_esc_codes = value.contains(KeyboardModes::DISAMBIGUATE_ESC_CODES);
        mode.set(TermMode::DISAMBIGUATE_ESC_CODES, disambiguate_esc_codes);

        let report_event_types = value.contains(KeyboardModes::REPORT_EVENT_TYPES);
        mode.set(TermMode::REPORT_EVENT_TYPES, report_event_types);

        let report_alternate_keys = value.contains(KeyboardModes::REPORT_ALTERNATE_KEYS);
        mode.set(TermMode::REPORT_ALTERNATE_KEYS, report_alternate_keys);

        let report_all_keys_as_esc = value.contains(KeyboardModes::REPORT_ALL_KEYS_AS_ESC);
        mode.set(TermMode::REPORT_ALL_KEYS_AS_ESC, report_all_keys_as_esc);

        let report_associated_text = value.contains(KeyboardModes::REPORT_ASSOCIATED_TEXT);
        mode.set(TermMode::REPORT_ASSOCIATED_TEXT, report_associated_text);

        mode
    }
}

impl Default for TermMode {
    fn default() -> TermMode {
        TermMode::SHOW_CURSOR
            | TermMode::LINE_WRAP
            | TermMode::ALTERNATE_SCROLL
            | TermMode::URGENCY_HINTS
    }
}

/// Convert a terminal point to a viewport relative point.
#[inline]
pub fn point_to_viewport(display_offset: usize, point: Point) -> Option<Point<usize>> {
    let viewport_line = point.line.0 + display_offset as i32;
    usize::try_from(viewport_line).ok().map(|line| Point::new(line, point.column))
}

/// Convert a viewport relative point to a terminal point.
#[inline]
pub fn viewport_to_point(display_offset: usize, point: Point<usize>) -> Point {
    let line = Line(point.line as i32) - display_offset;
    Point::new(line, point.column)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineDamageBounds {
    /// Damaged line number.
    pub line: usize,

    /// Leftmost damaged column.
    pub left: usize,

    /// Rightmost damaged column.
    pub right: usize,
}

impl LineDamageBounds {
    #[inline]
    pub fn new(line: usize, left: usize, right: usize) -> Self {
        Self { line, left, right }
    }

    #[inline]
    pub fn undamaged(line: usize, num_cols: usize) -> Self {
        Self { line, left: num_cols, right: 0 }
    }

    #[inline]
    pub fn reset(&mut self, num_cols: usize) {
        *self = Self::undamaged(self.line, num_cols);
    }

    #[inline]
    pub fn expand(&mut self, left: usize, right: usize) {
        self.left = cmp::min(self.left, left);
        self.right = cmp::max(self.right, right);
    }

    #[inline]
    pub fn is_damaged(&self) -> bool {
        self.left <= self.right
    }
}

/// Terminal damage information collected since the last [`Term::reset_damage`] call.
#[derive(Debug)]
pub enum TermDamage<'a> {
    /// The entire terminal is damaged.
    Full,

    /// Iterator over damaged lines in the terminal.
    Partial(TermDamageIterator<'a>),
}

/// Iterator over the terminal's viewport damaged lines.
#[derive(Clone, Debug)]
pub struct TermDamageIterator<'a> {
    line_damage: slice::Iter<'a, LineDamageBounds>,
    display_offset: usize,
}

impl<'a> TermDamageIterator<'a> {
    pub fn new(line_damage: &'a [LineDamageBounds], display_offset: usize) -> Self {
        let num_lines = line_damage.len();
        // Filter out invisible damage.
        let line_damage = &line_damage[..num_lines.saturating_sub(display_offset)];
        Self { display_offset, line_damage: line_damage.iter() }
    }
}

impl Iterator for TermDamageIterator<'_> {
    type Item = LineDamageBounds;

    fn next(&mut self) -> Option<Self::Item> {
        self.line_damage.find_map(|line| {
            line.is_damaged().then_some(LineDamageBounds::new(
                line.line + self.display_offset,
                line.left,
                line.right,
            ))
        })
    }
}

/// State of the terminal damage.
struct TermDamageState {
    /// Hint whether terminal should be damaged entirely regardless of the actual damage changes.
    full: bool,

    /// Information about damage on terminal lines.
    lines: Vec<LineDamageBounds>,

    /// Old terminal cursor point.
    last_cursor: Point,
}

impl TermDamageState {
    fn new(num_cols: usize, num_lines: usize) -> Self {
        let lines =
            (0..num_lines).map(|line| LineDamageBounds::undamaged(line, num_cols)).collect();

        Self { full: true, lines, last_cursor: Default::default() }
    }

    #[inline]
    fn resize(&mut self, num_cols: usize, num_lines: usize) {
        // Reset point, so old cursor won't end up outside of the viewport.
        self.last_cursor = Default::default();
        self.full = true;

        self.lines.clear();
        self.lines.reserve(num_lines);
        for line in 0..num_lines {
            self.lines.push(LineDamageBounds::undamaged(line, num_cols));
        }
    }

    /// Damage point inside of the viewport.
    #[inline]
    fn damage_point(&mut self, point: Point<usize>) {
        self.damage_line(point.line, point.column.0, point.column.0);
    }

    /// Expand `line`'s damage to span at least `left` to `right` column.
    #[inline]
    fn damage_line(&mut self, line: usize, left: usize, right: usize) {
        self.lines[line].expand(left, right);
    }

    /// Reset information about terminal damage.
    fn reset(&mut self, num_cols: usize) {
        self.full = false;
        self.lines.iter_mut().for_each(|line| line.reset(num_cols));
    }
}

pub struct Term<T> {
    /// Terminal focus controlling the cursor shape.
    pub is_focused: bool,

    /// Cursor for keyboard selection.
    pub vi_mode_cursor: ViModeCursor,

    pub selection: Option<Selection>,

    /// Currently active grid.
    ///
    /// Tracks the screen buffer currently in use. While the alternate screen buffer is active,
    /// this will be the alternate grid. Otherwise it is the primary screen buffer.
    grid: Grid<Cell>,

    /// Currently inactive grid.
    ///
    /// Opposite of the active grid. While the alternate screen buffer is active, this will be the
    /// primary grid. Otherwise it is the alternate screen buffer.
    inactive_grid: Grid<Cell>,

    /// Index into `charsets`, pointing to what ASCII is currently being mapped to.
    active_charset: CharsetIndex,

    /// Tabstops.
    tabs: TabStops,

    /// Kaava P16: the inactive buffer's tab stops (xterm.js's are each buffer's: the alternate
    /// buffer's are the defaults again whenever it is cleared, on leaving it).
    inactive_tabs: TabStops,

    /// Mode flags.
    mode: TermMode,

    /// Scroll region.
    ///
    /// Range going from top to bottom of the terminal, indexed from the top of the viewport.
    scroll_region: Range<Line>,

    /// Modified terminal colors.
    colors: Colors,

    /// Current style of the cursor.
    cursor_style: Option<CursorStyle>,

    /// Proxy for sending events to the event loop.
    event_proxy: T,

    /// Current title of the window.
    title: Option<String>,

    /// Stack of saved window titles. When a title is popped from this stack, the `title` for the
    /// term is set.
    title_stack: Vec<Option<String>>,

    /// The stack for the keyboard modes.
    keyboard_mode_stack: Vec<KeyboardModes>,

    /// Currently inactive keyboard mode stack.
    inactive_keyboard_mode_stack: Vec<KeyboardModes>,

    /// Information about damaged cells.
    damage: TermDamageState,

    /// Kaava P7: the main screen's scroll region while the alternate screen is up (each xterm.js
    /// buffer has its own `scrollTop` / `scrollBottom`; the alternate one starts as the screen).
    main_scroll_region: Range<Line>,

    /// Kaava P7: xterm.js's parser `precedingJoinState`, as the width it holds: 0 when a
    /// zero-width character would join nothing (after anything but a print, see
    /// `Handler::reset_join_state`, or after a zero-width character printed on its own).
    join_width: usize,

    /// Kaava P11: `join_width` as it was when the parser last left a print (the join state xterm.js's
    /// CSI handlers see: it is reset after the handler runs, not before).
    last_join_width: usize,

    /// Kaava P7: something was printed since the last other action (an xterm.js print run).
    printing: bool,

    /// Kaava P7: xterm.js's reverse wraparound (`?45`): a backspace at the first column goes
    /// back over a soft wrap.
    reverse_wrap: bool,

    /// Kaava P11: xterm.js's `CharsetService.charset`, the mapping printing uses. The designations
    /// (G0-G3, kept in every cursor's `charsets`, identical, as xterm.js has one set) and the
    /// level (`active_charset`) are global in xterm.js, not part of a saved cursor; DECSC saves
    /// only this mapping and DECRC restores only it, so it can differ from the level's set.
    charset: StandardCharset,

    /// Kaava P11: each buffer's `savedCharset` (main, alternate): the mapping DECSC saved.
    saved_charset: [StandardCharset; 2],

    /// Kaava P15: xterm.js's pen beyond the template cell (`XtermPen`), and each buffer's saved
    /// `FgFlags.UNDERLINE` and `HAS_EXTENDED` (main, alternate).
    xpen: XtermPen,
    saved_pen: [(bool, bool); 2],

    /// Kaava P13: xterm.js's link service and its line markers (`xterm_links`).
    links: xterm_links::Links,

    /// Kaava P13: xterm.js's main buffer `ybase` (its history rows, the cold ones too, which this
    /// `Term` does not hold): the markers' line numbers count from the top of that list.
    xbase_main: i64,

    /// Kaava P13: xterm.js's `scrollback` (Kaava's 10 000; `Term::xterm_resize` sets it again).
    xterm_scrollback: usize,

    /// Kaava P20: how many times xterm.js would have cleared its main buffer's scrollback: ED 3
    /// in any form (`Handler::clear_screen` with `ClearMode::Saved`, from `CSI ? 3 J` too) while
    /// the main screen is active, and RIS. Its embedder clears what it keeps of that history
    /// beyond this `Term` (Kaava's cold history) when the count moves.
    scrollback_clears: u64,

    /// Kaava P20: the history rows xterm.js holds above this `Term`'s own history (Kaava's cold
    /// rows at the current width), set by the embedder: ED 3 moves the saved cursor by them too.
    rows_above: usize,

    /// Kaava P21: an erase in progress is DECSED / DECSEL (`respectProtect`): protected cells stay.
    selective: bool,

    /// Kaava P23: where xterm.js's `x` is `cols + 1`: a zero-width character that joined nothing
    /// was printed at a pending wrap (`x == cols`), past the row's end. It holds while the cursor
    /// stays at that point with the wrap pending and nothing else is printed (`Term::overflow`).
    xoverflow: Option<Point>,

    /// Kaava P23: each buffer's saved `x` is `cols + 1` (DECSC saved an overflowing cursor):
    /// main, alternate.
    saved_overflow: [bool; 2],

    /// Kaava P7: xterm.js's alternate buffer `lines.maxLength`. It is the rows when the buffer
    /// was last cleared (on leaving it, and on reset), and grows with every resize while it is
    /// empty (its shrink is skipped then): until it is next resized, the alternate screen keeps
    /// that many lines less the screen as history.
    alt_max_length: usize,

    /// Config directly for the terminal.
    config: Config,
}

/// Kaava P15: the parts of xterm.js's pen (`AttributeData`) that a cell does not hold as they
/// are. xterm.js keeps the underline style, its colour and the link in `extended`, which a cell
/// takes only while `BgFlags.HAS_EXTENDED` is set; `updateExtended` sets that bit from the
/// style and the link alone, and only some sequences call it (not SGR 58). DECSC saves `fg` and
/// `bg` (the underline bit, `HAS_EXTENDED`), not `extended`, and DECRC keeps the `extended` in use.
#[derive(Clone, Debug, Default)]
pub struct XtermPen {
    /// `FgFlags.UNDERLINE`.
    pub underline: bool,
    /// `BgFlags.HAS_EXTENDED`.
    pub has_extended: bool,
    /// `extended.underlineStyle`: 0 none, 1 single, 2 double, 3 curly, 4 dotted, 5 dashed.
    pub style: u8,
    /// `extended.underlineColor`, `None` while its colour mode is the default.
    pub underline_color: Option<Color>,
    /// The link of `extended.urlId`.
    pub link: Option<cell::Hyperlink>,
}

impl XtermPen {
    /// `ExtendedAttrs.isEmpty` (its style reads as dashed while there is a link).
    fn update_extended(&mut self) {
        self.has_extended = self.style != 0 || self.link.is_some();
    }
}

/// Configuration options for the [`Term`].
// Kaava P3: `char_width` is compared by address, which is enough to tell configs apart.
#[allow(unpredictable_function_pointer_comparisons)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// The maximum amount of scrolling history.
    pub scrolling_history: usize,

    /// Default cursor style to reset the cursor to.
    pub default_cursor_style: CursorStyle,

    /// Cursor style for Vi mode.
    pub vi_mode_cursor_style: Option<CursorStyle>,

    /// The characters which terminate semantic selection.
    ///
    /// The default value is [`SEMANTIC_ESCAPE_CHARS`].
    pub semantic_escape_chars: String,

    /// Whether to enable kitty keyboard protocol.
    pub kitty_keyboard: bool,

    /// OSC52 support mode.
    pub osc52: Osc52,

    /// Kaava P3: the number of cells a printed char occupies (`None`: not printable). Defaults
    /// to unicode-width's, as upstream; Kaava gives xterm.js's unicode11 table.
    pub char_width: fn(char) -> Option<usize>,

    /// Kaava P7: where the two differ, behave as xterm.js 6.0.0 does (the terminal Kaava draws
    /// with), so that this state stays the one xterm.js shows: `ED 2` clears the screen in place
    /// (nothing goes to the history), `ED 0` with a wrap pending and `ED 1` on the second row are
    /// xterm.js's, `CSI S` and `DL` add nothing to the history and `IL` / `DL` home the column, the
    /// saved cursor follows the lines it was saved on as they scroll into the history (xterm.js
    /// saves an absolute line), `DECRC` clamps it and clears a pending wrap, and leaving `?1049`
    /// restores it. Resizing as xterm.js does is `Term::xterm_resize`. Off by default (upstream).
    pub xterm_js: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            scrolling_history: 10000,
            semantic_escape_chars: SEMANTIC_ESCAPE_CHARS.to_owned(),
            default_cursor_style: Default::default(),
            vi_mode_cursor_style: Default::default(),
            kitty_keyboard: Default::default(),
            osc52: Default::default(),
            char_width: UnicodeWidthChar::width,
            xterm_js: false,
        }
    }
}

/// OSC 52 behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize), serde(rename_all = "lowercase"))]
pub enum Osc52 {
    /// The handling of the escape sequence is disabled.
    Disabled,
    /// Only copy sequence is accepted.
    ///
    /// This option is the default as a compromise between entirely
    /// disabling it (the most secure) and allowing `paste` (the less secure).
    #[default]
    OnlyCopy,
    /// Only paste sequence is accepted.
    OnlyPaste,
    /// Both are accepted.
    CopyPaste,
}

impl<T> Term<T> {
    #[inline]
    pub fn scroll_display(&mut self, scroll: Scroll)
    where
        T: EventListener,
    {
        let old_display_offset = self.grid.display_offset();
        self.grid.scroll_display(scroll);
        self.event_proxy.send_event(Event::MouseCursorDirty);

        // Clamp vi mode cursor to the viewport.
        let viewport_start = -(self.grid.display_offset() as i32);
        let viewport_end = viewport_start + self.bottommost_line().0;
        let vi_cursor_line = &mut self.vi_mode_cursor.point.line.0;
        *vi_cursor_line = cmp::min(viewport_end, cmp::max(viewport_start, *vi_cursor_line));
        self.vi_mode_recompute_selection();

        // Damage everything if display offset changed.
        if old_display_offset != self.grid().display_offset() {
            self.mark_fully_damaged();
        }
    }

    pub fn new<D: Dimensions>(config: Config, dimensions: &D, event_proxy: T) -> Term<T> {
        let num_cols = dimensions.columns();
        let num_lines = dimensions.screen_lines();

        let history_size = config.scrolling_history;
        let grid = Grid::new(num_lines, num_cols, history_size);
        let inactive_grid = Grid::new(num_lines, num_cols, 0);

        let tabs = TabStops::new(grid.columns());

        let scroll_region = Line(0)..Line(grid.screen_lines() as i32);

        // Initialize terminal damage, covering the entire terminal upon launch.
        let damage = TermDamageState::new(num_cols, num_lines);

        Term {
            inactive_grid,
            scroll_region,
            event_proxy,
            damage,
            join_width: 0,
            last_join_width: 0,
            charset: StandardCharset::Ascii,
            saved_charset: [StandardCharset::Ascii; 2],
            xpen: Default::default(),
            saved_pen: [(false, false); 2],
            links: Default::default(),
            xbase_main: 0,
            xterm_scrollback: 10_000,
            scrollback_clears: 0,
            rows_above: 0,
            selective: false,
            xoverflow: None,
            saved_overflow: [false; 2],
            printing: false,
            reverse_wrap: false,
            alt_max_length: num_lines,
            main_scroll_region: Line(0)..Line(num_lines as i32),
            config,
            grid,
            inactive_tabs: TabStops::new(num_cols),
            tabs,
            inactive_keyboard_mode_stack: Default::default(),
            keyboard_mode_stack: Default::default(),
            active_charset: Default::default(),
            vi_mode_cursor: Default::default(),
            cursor_style: Default::default(),
            colors: color::Colors::default(),
            title_stack: Default::default(),
            is_focused: Default::default(),
            selection: Default::default(),
            title: Default::default(),
            mode: Default::default(),
        }
    }

    /// Collect the information about the changes in the lines, which
    /// could be used to minimize the amount of drawing operations.
    ///
    /// The user controlled elements, like `Vi` mode cursor and `Selection` are **not** part of the
    /// collected damage state. Those could easily be tracked by comparing their old and new
    /// value between adjacent frames.
    ///
    /// After reading damage [`reset_damage`] should be called.
    ///
    /// [`reset_damage`]: Self::reset_damage
    #[must_use]
    pub fn damage(&mut self) -> TermDamage<'_> {
        // Ensure the entire terminal is damaged after entering insert mode.
        // Leaving is handled in the ansi handler.
        if self.mode.contains(TermMode::INSERT) {
            self.mark_fully_damaged();
        }

        let previous_cursor = mem::replace(&mut self.damage.last_cursor, self.grid.cursor.point);

        if self.damage.full {
            return TermDamage::Full;
        }

        // Add information about old cursor position and new one if they are not the same, so we
        // cover everything that was produced by `Term::input`.
        if self.damage.last_cursor != previous_cursor {
            // Cursor coordinates are always inside viewport even if you have `display_offset`.
            let point = Point::new(previous_cursor.line.0 as usize, previous_cursor.column);
            self.damage.damage_point(point);
        }

        // Always damage current cursor.
        self.damage_cursor();

        // NOTE: damage which changes all the content when the display offset is non-zero (e.g.
        // scrolling) is handled via full damage.
        let display_offset = self.grid().display_offset();
        TermDamage::Partial(TermDamageIterator::new(&self.damage.lines, display_offset))
    }

    /// Resets the terminal damage information.
    pub fn reset_damage(&mut self) {
        self.damage.reset(self.columns());
    }

    #[inline]
    fn mark_fully_damaged(&mut self) {
        self.damage.full = true;
    }

    /// Set new options for the [`Term`].
    pub fn set_options(&mut self, options: Config)
    where
        T: EventListener,
    {
        let old_config = mem::replace(&mut self.config, options);

        let title_event = match &self.title {
            Some(title) => Event::Title(title.clone()),
            None => Event::ResetTitle,
        };

        self.event_proxy.send_event(title_event);

        if self.mode.contains(TermMode::ALT_SCREEN) {
            self.inactive_grid.update_history(self.config.scrolling_history);
        } else {
            self.grid.update_history(self.config.scrolling_history);
        }

        if self.config.kitty_keyboard != old_config.kitty_keyboard {
            self.keyboard_mode_stack = Vec::new();
            self.inactive_keyboard_mode_stack = Vec::new();
            self.mode.remove(TermMode::KITTY_KEYBOARD_PROTOCOL);
        }

        // Damage everything on config updates.
        self.mark_fully_damaged();
    }

    /// Convert the active selection to a String.
    pub fn selection_to_string(&self) -> Option<String> {
        let selection_range = self.selection.as_ref().and_then(|s| s.to_range(self))?;
        let SelectionRange { start, end, .. } = selection_range;

        let mut res = String::new();

        match self.selection.as_ref() {
            Some(Selection { ty: SelectionType::Block, .. }) => {
                for line in (start.line.0..end.line.0).map(Line::from) {
                    res += self
                        .line_to_string(line, start.column..end.column, start.column.0 != 0)
                        .trim_end();
                    res += "\n";
                }

                res += self.line_to_string(end.line, start.column..end.column, true).trim_end();
            },
            Some(Selection { ty: SelectionType::Lines, .. }) => {
                res = self.bounds_to_string(start, end) + "\n";
            },
            _ => {
                res = self.bounds_to_string(start, end);
            },
        }

        Some(res)
    }

    /// Convert range between two points to a String.
    pub fn bounds_to_string(&self, start: Point, end: Point) -> String {
        let mut res = String::new();

        for line in (start.line.0..=end.line.0).map(Line::from) {
            let start_col = if line == start.line { start.column } else { Column(0) };
            let end_col = if line == end.line { end.column } else { self.last_column() };

            res += &self.line_to_string(line, start_col..end_col, line == end.line);
        }

        res.strip_suffix('\n').map(str::to_owned).unwrap_or(res)
    }

    /// Convert a single line in the grid to a String.
    fn line_to_string(
        &self,
        line: Line,
        mut cols: Range<Column>,
        include_wrapped_wide: bool,
    ) -> String {
        let mut text = String::new();

        let grid_line = &self.grid[line];
        let line_length = cmp::min(grid_line.line_length(), cols.end + 1);

        // Include wide char when trailing spacer is selected.
        if grid_line[cols.start].flags.contains(Flags::WIDE_CHAR_SPACER) {
            cols.start -= 1;
        }

        let mut tab_mode = false;
        for column in (cols.start.0..line_length.0).map(Column::from) {
            let cell = &grid_line[column];

            // Skip over cells until next tab-stop once a tab was found.
            if tab_mode {
                if self.tabs[column] || cell.c != ' ' {
                    tab_mode = false;
                } else {
                    continue;
                }
            }

            if cell.c == '\t' {
                tab_mode = true;
            }

            if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                // Push cells primary character.
                text.push(cell.c);

                // Push zero-width characters.
                for c in cell.zerowidth().into_iter().flatten() {
                    text.push(*c);
                }
            }
        }

        if cols.end >= self.columns() - 1
            && (line_length.0 == 0
                || !self.grid[line][line_length - 1].flags.contains(Flags::WRAPLINE))
        {
            text.push('\n');
        }

        // If wide char is not part of the selection, but leading spacer is, include it.
        if line_length == self.columns()
            && line_length.0 >= 2
            && grid_line[line_length - 1].flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            && include_wrapped_wide
        {
            text.push(self.grid[line - 1i32][Column(0)].c);
        }

        text
    }

    /// Terminal content required for rendering.
    #[inline]
    pub fn renderable_content(&self) -> RenderableContent<'_>
    where
        T: EventListener,
    {
        RenderableContent::new(self)
    }

    /// Access to the raw grid data structure.
    pub fn grid(&self) -> &Grid<Cell> {
        &self.grid
    }

    /// Mutable access to the raw grid data structure.
    pub fn grid_mut(&mut self) -> &mut Grid<Cell> {
        &mut self.grid
    }

    /// Kaava P2: the main screen's grid, also while the alternate screen is up (then it is the
    /// inactive one).
    pub fn main_grid(&self) -> &Grid<Cell> {
        if self.mode.contains(TermMode::ALT_SCREEN) { &self.inactive_grid } else { &self.grid }
    }

    /// Kaava P23: whether xterm.js's cursor is at `x = cols + 1` (one past a pending wrap; see
    /// `xoverflow`).
    fn overflow(&self) -> bool {
        self.config.xterm_js && self.grid.cursor.input_needs_wrap && self.xoverflow == Some(self.grid.cursor.point)
    }

    /// Kaava P23: xterm.js's cursor `x`: the column, `cols` while a wrap is pending, and `cols + 1`
    /// after a zero-width character that joined nothing was printed there (CPR reports `x + 1`).
    pub fn xterm_cursor_x(&self) -> usize {
        let cursor = &self.grid.cursor;
        cursor.point.column.0 + usize::from(cursor.input_needs_wrap) + usize::from(self.overflow())
    }

    /// Kaava P23: whether each buffer's saved `x` (xterm.js's `savedX`) is `cols + 1`, one more
    /// than the saved cursor's pending wrap: `(main, alternate)`. DECRC clamps it, so only a
    /// snapshot and a dump see it.
    pub fn xterm_saved_overflow(&self) -> [bool; 2] {
        self.saved_overflow
    }

    /// Kaava P22: the alternate screen's grid, also while the main screen is up (then it is the
    /// inactive one). Its `saved_cursor` is xterm.js's alternate buffer `savedX` / `savedY`, kept
    /// across `?1049l`; the pen bits and the mapping that DECSC saved there are
    /// `xterm_pen().1[1]` and `xterm_charsets().1[1]`.
    pub fn alt_grid(&self) -> &Grid<Cell> {
        if self.mode.contains(TermMode::ALT_SCREEN) { &self.grid } else { &self.inactive_grid }
    }

    /// Kaava P26: the alternate buffer's `lines.maxLength` in xterm.js, read-only. It never shrinks
    /// while the buffer is empty (`Buffer.resize`), so after the rows shrank it is more than the
    /// screen's rows and the buffer keeps lines scrolled off its top; a fresh terminal's is the rows.
    pub fn xterm_alt_max_length(&self) -> usize {
        self.alt_max_length
    }

    /// Kaava P22: each buffer's tab stops by column, `true` where one is set: `(main, alternate)`,
    /// whichever is active. xterm.js keeps them per buffer (P16; the alternate one's are the
    /// defaults again whenever it is left), and keeps stops past a narrowing, so a slice can be
    /// longer than the screen.
    pub fn tab_stops(&self) -> (&[bool], &[bool]) {
        let (active, inactive) = (self.tabs.tabs.as_slice(), self.inactive_tabs.tabs.as_slice());
        if self.mode.contains(TermMode::ALT_SCREEN) { (inactive, active) } else { (active, inactive) }
    }

    /// Kaava P7: xterm.js's reverse wraparound mode (`?45`).
    pub fn reverse_wraparound(&self) -> bool {
        self.reverse_wrap
    }

    /// Kaava P2: the scroll region (DECSTBM), top inclusive, bottom exclusive.
    pub fn scroll_region(&self) -> Range<Line> {
        self.scroll_region.clone()
    }

    /// Kaava P23: the main screen's scroll region, also while the alternate screen is up (xterm.js
    /// keeps a region per buffer, and `?1049l` / `?47l` bring the main one back), top inclusive,
    /// bottom exclusive.
    pub fn main_scroll_region(&self) -> Range<Line> {
        if self.mode.contains(TermMode::ALT_SCREEN) { self.main_scroll_region.clone() } else { self.scroll_region.clone() }
    }

    /// Kaava P2: the character set selected by SO / SI (G1 / G0) or a locking shift.
    pub fn active_charset(&self) -> CharsetIndex {
        self.active_charset
    }

    /// Kaava P11: with `Config::xterm_js`, the mapping printing uses (xterm.js's
    /// `CharsetService.charset`), which DECRC can make differ from the active set's, and the one
    /// each buffer's DECSC saved (main, alternate). The designations are every cursor's `charsets`.
    pub fn xterm_charsets(&self) -> (StandardCharset, [StandardCharset; 2]) {
        (self.charset, self.saved_charset)
    }

    /// Kaava P13: whether xterm.js still has the data of `link` (`OscLinkService.getLinkData`).
    /// A link whose every line went (trimmed, deleted, erased by ED, or on the alternate screen
    /// that was left) has none: its cells and the pen keep it, xterm.js draws them with its link
    /// underline, and nothing opens them. Always true for a link without an xterm.js `urlId`.
    pub fn link_alive(&self, link: &cell::Hyperlink) -> bool {
        link.url_id() == 0 || self.links.alive(link.url_id())
    }

    /// Kaava P13: a resize's list events (`grid::xterm_reflow::LineEvent`) on `buffer`'s markers,
    /// the grid's oldest row being xterm.js's line `offset`. A trim of the main grid's rows takes
    /// the oldest lines of the list, which are the cold ones: it is not applied (the main grid
    /// holds fewer rows than xterm.js's `scrollback`, so its own resize never trims).
    fn link_resize_events(&mut self, buffer: xterm_links::Buffer, offset: i64, events: &[crate::grid::xterm_reflow::LineEvent]) {
        use crate::grid::xterm_reflow::LineEvent;
        for &event in events {
            let event = match event {
                LineEvent::Trim(_) if buffer == xterm_links::Buffer::Main && offset > 0 => continue,
                LineEvent::Trim(n) => xterm_links::Event::Trim(n as i64),
                LineEvent::Insert { index, amount } => xterm_links::Event::Insert { index: offset + index as i64, amount: amount as i64 },
                LineEvent::Delete { index, amount } => xterm_links::Event::Delete { index: offset + index as i64, amount: amount as i64 },
            };
            self.links.event(buffer, event);
        }
    }

    /// Kaava P15: xterm.js's pen beyond the cursor's template cell, and each buffer's saved
    /// underline bit and `HAS_EXTENDED` (main, alternate), with `Config::xterm_js`.
    pub fn xterm_pen(&self) -> (&XtermPen, [(bool, bool); 2]) {
        (&self.xpen, self.saved_pen)
    }

    /// Kaava P15: the template cell's underline, its colour and its link as xterm.js's pen gives
    /// them to a cell: the underline style and colour from `extended` only while it is used, the
    /// style single without it; the link only while it is used.
    fn apply_xterm_pen(&mut self) {
        let pen = &self.xpen;
        let template = &mut self.grid.cursor.template;
        template.flags.remove(Flags::ALL_UNDERLINES);
        if pen.underline {
            template.flags.insert(match if pen.has_extended { pen.style } else { 0 } {
                2 => Flags::DOUBLE_UNDERLINE,
                3 => Flags::UNDERCURL,
                4 => Flags::DOTTED_UNDERLINE,
                5 => Flags::DASHED_UNDERLINE,
                _ => Flags::UNDERLINE,
            });
        }
        let color = if pen.underline && pen.has_extended { pen.underline_color } else { None };
        let link = if pen.has_extended { pen.link.clone() } else { None };
        template.set_underline_color(color);
        template.set_hyperlink(link);
    }

    /// Kaava P15: what xterm.js's `saveCursor` keeps of the pen: `fg` and `bg`. The saved template
    /// is the pen without `extended` (an underline is single), as xterm.js's `savedCurAttrData`
    /// reads.
    fn save_xterm_pen(&mut self) {
        let buffer = self.buffer_index();
        self.saved_pen[buffer] = (self.xpen.underline, self.xpen.has_extended);
        let saved = &mut self.grid.saved_cursor.template;
        let underline = self.xpen.underline;
        saved.flags.remove(Flags::ALL_UNDERLINES);
        if underline {
            saved.flags.insert(Flags::UNDERLINE);
        }
        saved.set_underline_color(None);
        saved.set_hyperlink(None);
    }

    /// Kaava P13: the buffer whose markers an event of the active screen moves.
    fn link_buffer(&self) -> xterm_links::Buffer {
        if self.mode.contains(TermMode::ALT_SCREEN) { xterm_links::Buffer::Alt } else { xterm_links::Buffer::Main }
    }

    /// Kaava P13: xterm.js's `ybase` of the active buffer.
    fn xbase(&self) -> i64 {
        if self.mode.contains(TermMode::ALT_SCREEN) { self.grid.history_size() as i64 } else { self.xbase_main }
    }

    /// Kaava P13: a `CircularList` event on the active buffer's lines (`xterm_links`).
    #[inline]
    fn link_event(&mut self, event: xterm_links::Event) {
        if self.config.xterm_js && !self.links.is_empty() {
            let buffer = self.link_buffer();
            self.links.event(buffer, event);
        }
    }

    /// Kaava P13: the events of xterm.js's `BufferService.scroll` (a line feed at the bottom of
    /// the scroll region), before the scroll: with the region at the top, a line inserted below
    /// its bottom unless that is the last row (then pushed), and the oldest line trimmed when the
    /// buffer is full (else `ybase` grows). A region lower down moves lines in place: no event.
    fn xterm_scroll_events(&mut self) {
        if !self.config.xterm_js || self.scroll_region.start != 0 {
            return;
        }
        let (rows, bottom) = (self.screen_lines() as i64, self.scroll_region.end.0 as i64 - 1);
        let alt = self.mode.contains(TermMode::ALT_SCREEN);
        let full = if alt {
            self.grid.history_size() + self.screen_lines() >= self.alt_max_length
        } else {
            self.xbase_main >= self.xterm_scrollback as i64
        };
        if bottom + 1 < rows {
            let index = self.xbase() + bottom + 1;
            self.link_event(xterm_links::Event::Insert { index, amount: 1 });
        }
        if full {
            self.link_event(xterm_links::Event::Trim(1));
        } else if !alt {
            self.xbase_main += 1;
        }
    }

    /// Kaava P13: xterm.js's `addLineToLink` for the pen's link on the cursor's line, which
    /// `print` does for every char (before the char wraps).
    #[inline]
    fn link_print_line(&mut self) {
        // Kaava P15: the pen's link, also while `HAS_EXTENDED` hides it from the cells.
        let url_id = self.xpen.link.as_ref().map_or(0, cell::Hyperlink::url_id);
        if url_id != 0 {
            let (buffer, line) = (self.link_buffer(), self.xbase() + self.grid.cursor.point.line.0 as i64);
            self.links.add_line(url_id, buffer, line);
        }
    }

    /// Kaava P11: the designations G0-G3, the same in every cursor (xterm.js has one set).
    fn set_charsets(&mut self, sets: Charsets) {
        self.grid.cursor.charsets = sets.clone();
        self.grid.saved_cursor.charsets = sets.clone();
        self.inactive_grid.cursor.charsets = sets.clone();
        self.inactive_grid.saved_cursor.charsets = sets;
    }

    /// Kaava P11: which `saved_charset` belongs to the active buffer.
    fn buffer_index(&self) -> usize {
        usize::from(self.mode.contains(TermMode::ALT_SCREEN))
    }

    /// Kaava P20: how many times xterm.js would have cleared its main buffer's scrollback so far
    /// (ED 3 in any form with the main screen active, and RIS): when it moves, the history an
    /// embedder keeps beyond this `Term` is gone too.
    pub fn scrollback_clears(&self) -> u64 {
        self.scrollback_clears
    }

    /// Kaava P20: the history rows xterm.js holds above this `Term`'s own history, at the current
    /// width (an embedder's cold rows). ED 3 moves the saved cursor down by them as well as by the
    /// rows it clears here, as xterm.js's absolute `savedY` stays while its whole scrollback goes;
    /// it then sets them back to 0, as does RIS.
    pub fn set_rows_above(&mut self, rows: usize) {
        self.rows_above = rows;
    }

    /// Kaava P2: the window title (OSC 0 / 2), if one is set.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Kaava P2: the cursor style the application set (DECSCUSR), `None` if it never set one.
    pub fn cursor_style_set(&self) -> Option<CursorStyle> {
        self.cursor_style
    }

    /// Kaava P4: hands the main screen's history rows older than the newest `keep` to `f`,
    /// oldest first, with whether each continues on the next row (a wrapped line), then drops
    /// them. It only cuts between logical lines: when the cut would leave the kept history
    /// starting inside a wrapped line, the rest of that line goes too (so fewer than `keep` rows
    /// may be left). With `keep` at or above the history size, it does nothing.
    pub fn drain_history(&mut self, keep: usize, mut f: impl FnMut(&Row<Cell>, bool)) {
        let grid = if self.mode.contains(TermMode::ALT_SCREEN) {
            &mut self.inactive_grid
        } else {
            &mut self.grid
        };
        let history = grid.history_size();
        if history <= keep {
            // Kaava P24: nothing to drain, but rows cached since and not used are given back.
            grid.drop_oldest_history(0);
            return;
        }
        let oldest = -(history as i32);
        // Kaava P7: a row continues on the next one when the next one is wrapped.
        let continues = |grid: &Grid<Cell>, line: i32| grid[Line(line + 1)].wrapped();
        let mut count = history - keep;
        while count < history && continues(grid, oldest + count as i32 - 1) {
            count += 1;
        }
        for line in oldest..oldest + count as i32 {
            f(&grid[Line(line)], continues(grid, line));
        }
        grid.drop_oldest_history(count);
        self.selection = None;
    }

    /// Kaava P27: whether [`Term::skip_plain_lines`] may stand in for plain lines now: with
    /// `Config::xterm_js`, the main screen, the scroll region the whole screen, the cursor in
    /// the first column with no wrap pending (nor P23's `x = cols + 1`), the viewport at the
    /// bottom, and no link registered (P13: a line feed moves their markers, and a print adds its
    /// line to the pen's link; a link in the pen whose data went adds nothing).
    pub fn can_skip_plain_lines(&self) -> bool {
        self.config.xterm_js
            && !self.mode.contains(TermMode::ALT_SCREEN)
            && self.scroll_region.start == Line(0)
            && self.scroll_region.end == Line(self.screen_lines() as i32)
            && self.grid.cursor.point.column == Column(0)
            && !self.grid.cursor.input_needs_wrap
            && self.xoverflow.is_none()
            && self.grid.display_offset() == 0
            && self.links.is_empty()
    }

    /// Kaava P27: what `n` plain lines do to everything but the cells, where
    /// [`Term::can_skip_plain_lines`] holds. A plain line is printed text that fits on its row
    /// (no wrap) and then CR LF, its SGRs given to the parser apart. Each line feed takes the
    /// cursor down to the bottom row, ending the wrap of the row it goes onto, and then
    /// scrolls, as `linefeed` does: xterm.js's `ybase` grows until its scrollback is full (P13;
    /// with no link registered, a trim moves nothing), the saved cursor goes up with the lines
    /// (P7) and the vi cursor too. The rows the lines would have printed, scrolled and added to
    /// the history are left as they are: this is for an embedder that drops lines it knows
    /// enough lines after them will scroll out of everything it keeps, with what is there now.
    pub fn skip_plain_lines(&mut self, n: usize) {
        debug_assert!(self.can_skip_plain_lines());
        let bottom = self.screen_lines() as i32 - 1;
        let line = self.grid.cursor.point.line.0;
        let moves = cmp::min(n, (bottom - line).max(0) as usize);
        for y in line + 1..=line + moves as i32 {
            self.grid[Line(y)].set_wrapped(false);
        }
        self.grid.cursor.point.line += moves as i32;
        self.grid.cursor.input_needs_wrap = false;
        self.xoverflow = None;
        let scrolls = n - moves;
        if scrolls == 0 {
            return;
        }
        let scrollback = self.xterm_scrollback as i64;
        if self.xbase_main < scrollback {
            self.xbase_main = cmp::min(self.xbase_main + scrolls as i64, scrollback);
        }
        // Kaava P28: no further than the floor, and no count wrapped into an `i32`.
        self.grid.saved_cursor.point.line = saved_line_up(self.grid.saved_cursor.point.line, scrolls);
        let region = self.scroll_region.clone();
        // A rotation by the region's height or more leaves nothing of the selection.
        let delta = cmp::min(scrolls, region.end.0 as usize + 1) as i32;
        self.selection = self.selection.take().and_then(|s| s.rotate(self, &region, delta));
        let vi = &mut self.vi_mode_cursor.point.line;
        if Line(0) <= *vi && region.end > *vi {
            *vi = cmp::max(*vi - delta, Line(0));
        }
        self.mark_fully_damaged();
    }

    /// Resize terminal to new dimensions.
    pub fn resize<S: Dimensions>(&mut self, size: S) {
        let old_cols = self.columns();
        let old_lines = self.screen_lines();

        let num_cols = size.columns();
        let num_lines = size.screen_lines();

        if old_cols == num_cols && old_lines == num_lines {
            debug!("Term::resize dimensions unchanged");
            return;
        }

        debug!("New num_cols is {num_cols} and num_lines is {num_lines}");

        // Move vi mode cursor with the content.
        let history_size = self.history_size();
        let mut delta = num_lines as i32 - old_lines as i32;
        let min_delta = cmp::min(0, num_lines as i32 - self.grid.cursor.point.line.0 - 1);
        delta = cmp::min(cmp::max(delta, min_delta), history_size as i32);
        self.vi_mode_cursor.point.line += delta;

        let is_alt = self.mode.contains(TermMode::ALT_SCREEN);
        self.grid.resize(!is_alt, num_lines, num_cols);
        self.inactive_grid.resize(is_alt, num_lines, num_cols);

        // Invalidate selection and tabs only when necessary.
        if old_cols != num_cols {
            self.selection = None;

            // Recreate tabs list.
            self.tabs.resize(num_cols);
        } else if let Some(selection) = self.selection.take() {
            let max_lines = cmp::max(num_lines, old_lines) as i32;
            let range = Line(0)..Line(max_lines);
            self.selection = selection.rotate(self, &range, -delta);
        }

        // Clamp vi cursor to viewport.
        let vi_point = self.vi_mode_cursor.point;
        let viewport_top = Line(-(self.grid.display_offset() as i32));
        let viewport_bottom = viewport_top + self.bottommost_line();
        self.vi_mode_cursor.point.line =
            cmp::max(cmp::min(vi_point.line, viewport_bottom), viewport_top);
        self.vi_mode_cursor.point.column = cmp::min(vi_point.column, self.last_column());

        // Reset scrolling region.
        self.scroll_region = Line(0)..Line(self.screen_lines() as i32);

        // Resize damage information.
        self.damage.resize(num_cols, num_lines);
    }

    /// Kaava P7: resizes both screens as xterm.js 6.0.0 does (`BufferSet.resize`, ported in
    /// `grid::xterm_reflow`): the main screen reflows, with `scrollback` lines of history as
    /// xterm.js's option of that name; the alternate one does not. `history_above`: rows older than
    /// the main screen's history are kept elsewhere (`XtermResize::history_above`). Unlike
    /// [`Term::resize`], a resize to the same size still runs, as in xterm.js (it clears a pending
    /// wrap and the scroll region). Selections and the vi mode cursor, which Kaava does not use,
    /// are cleared and clamped rather than moved with the text.
    pub fn xterm_resize<S: Dimensions>(&mut self, size: S, scrollback: usize, history_above: bool) {
        use crate::grid::xterm_reflow::XtermResize;
        let (old_cols, old_lines) = (self.columns(), self.screen_lines());
        self.xterm_scrollback = scrollback;
        // Kaava P13: the main grid's oldest row is xterm.js's line `xbase_main - history` (the
        // rows above it are cold); the alternate grid's is its first.
        let main_offset = self.xbase_main - self.main_grid().history_size() as i64;
        let (columns, lines) = (size.columns(), size.screen_lines());
        let max_length = old_lines + scrollback;
        let main = XtermResize { columns, lines, main: true, scrollback, max_length, history_above };
        if self.mode.contains(TermMode::ALT_SCREEN) {
            let events = self.inactive_grid.xterm_resize(&main);
            self.link_resize_events(xterm_links::Buffer::Main, main_offset, &events);
            let alt = XtermResize { main: false, max_length: self.alt_max_length, ..main };
            let events = self.grid.xterm_resize(&alt);
            self.link_resize_events(xterm_links::Buffer::Alt, 0, &events);
            self.alt_max_length = lines;
        } else {
            let events = self.grid.xterm_resize(&main);
            self.link_resize_events(xterm_links::Buffer::Main, main_offset, &events);
            self.inactive_grid.xterm_resize_empty(columns, lines);
            self.alt_max_length = cmp::max(self.alt_max_length, lines);
        }
        if self.config.xterm_js {
            // Kaava P16: `BufferSet.setupTabStops(newCols)`, for both buffers.
            self.tabs.xterm_setup(columns);
            self.inactive_tabs.xterm_setup(columns);
        } else if old_cols != columns {
            self.tabs.resize(columns);
        }
        // Kaava P23: `x` and `savedX` are clamped by the buffers that resize (the main one always,
        // the alternate one while it is shown; an alternate buffer not shown keeps its `savedX`).
        self.xoverflow = None;
        self.saved_overflow[0] = false;
        if self.mode.contains(TermMode::ALT_SCREEN) {
            self.saved_overflow[1] = false;
        }
        // Kaava P13: `ybase` after the resize (the cold rows are not reflowed: they keep counting
        // as they did).
        self.xbase_main = (main_offset + self.main_grid().history_size() as i64).clamp(0, scrollback as i64);
        self.selection = None;
        let vi = &mut self.vi_mode_cursor.point;
        vi.line = cmp::max(cmp::min(vi.line, Line(lines as i32 - 1)), Line(0));
        vi.column = cmp::min(vi.column, Column(columns - 1));
        self.scroll_region = Line(0)..Line(lines as i32);
        self.main_scroll_region = Line(0)..Line(lines as i32);
        if (old_cols, old_lines) != (columns, lines) {
            self.damage.resize(columns, lines);
        }
        self.mark_fully_damaged();
    }

    /// Active terminal modes.
    #[inline]
    pub fn mode(&self) -> &TermMode {
        &self.mode
    }

    /// Swap primary and alternate screen buffer.
    pub fn swap_alt(&mut self) {
        if !self.mode.contains(TermMode::ALT_SCREEN) {
            // Set alt screen cursor to the current primary screen cursor.
            self.inactive_grid.cursor = self.grid.cursor.clone();

            // Drop information about the primary screens saved cursor.
            self.grid.saved_cursor = self.grid.cursor.clone();
            // Kaava P23: `savedX = x`.
            self.saved_overflow[0] = self.overflow();
            // Kaava P11: that is xterm.js's `saveCursor` of `?1049h`: the mapping in use too.
            self.saved_charset[0] = self.charset;
            if self.config.xterm_js {
                self.save_xterm_pen();
            }

            // Kaava P7: xterm.js's alternate buffer is filled anew, at the screen's width.
            if self.config.xterm_js {
                let (columns, lines) = (self.columns(), self.screen_lines());
                let cursor = self.inactive_grid.cursor.clone();
                self.inactive_grid.xterm_resize_empty(columns, lines);
                self.inactive_grid.cursor = cursor;
            }

            // Reset alternate screen contents.
            self.inactive_grid.reset_region(..);
        }

        mem::swap(&mut self.keyboard_mode_stack, &mut self.inactive_keyboard_mode_stack);
        let keyboard_mode =
            self.keyboard_mode_stack.last().copied().unwrap_or(KeyboardModes::NO_MODE).into();
        self.set_keyboard_mode(keyboard_mode, KeyboardModesApplyBehavior::Replace);

        // Kaava P13: leaving the alternate buffer clears its markers (`activateNormalBuffer`).
        if self.config.xterm_js && self.mode.contains(TermMode::ALT_SCREEN) {
            self.links.event(xterm_links::Buffer::Alt, xterm_links::Event::ClearAll);
        }
        // Kaava P16: each buffer has its own tab stops; the alternate one's are reset when it is
        // cleared, on leaving it.
        if self.config.xterm_js {
            mem::swap(&mut self.tabs, &mut self.inactive_tabs);
            if self.mode.contains(TermMode::ALT_SCREEN) {
                self.inactive_tabs = TabStops::new(self.columns());
            }
        }
        mem::swap(&mut self.grid, &mut self.inactive_grid);
        // Kaava P7: each screen has its own scroll region, the alternate one starting as the
        // whole screen.
        if self.config.xterm_js {
            let rows = self.screen_lines();
            if self.mode.contains(TermMode::ALT_SCREEN) {
                self.scroll_region = self.main_scroll_region.clone();
                // Leaving it clears the alternate buffer (`Buffer.clear`), its history too, and
                // `ybase` goes to 0 under its saved cursor, which is absolute and stays.
                let history = self.inactive_grid.history_size() as i32;
                self.inactive_grid.saved_cursor.point.line += history;
                self.inactive_grid.update_history(0);
                self.alt_max_length = rows;
            } else {
                let screen = Line(0)..Line(rows as i32);
                self.main_scroll_region = mem::replace(&mut self.scroll_region, screen);
                self.grid.update_history(self.alt_max_length.saturating_sub(rows));
            }
        }
        self.mode ^= TermMode::ALT_SCREEN;
        self.selection = None;
        self.mark_fully_damaged();
    }

    /// Scroll screen down.
    ///
    /// Text moves down; clear at bottom
    /// Expects origin to be in scroll range.
    #[inline]
    fn scroll_down_relative(&mut self, origin: Line, mut lines: usize) {
        trace!("Scrolling down relative: origin={origin}, lines={lines}");

        lines = cmp::min(lines, (self.scroll_region.end - self.scroll_region.start).0 as usize);
        lines = cmp::min(lines, (self.scroll_region.end - origin).0 as usize);

        let region = origin..self.scroll_region.end;

        // Scroll selection.
        self.selection =
            self.selection.take().and_then(|s| s.rotate(self, &region, -(lines as i32)));

        // Scroll vi mode cursor.
        let line = &mut self.vi_mode_cursor.point.line;
        if region.start <= *line && region.end > *line {
            *line = cmp::min(*line + lines, region.end - 1);
        }

        // Scroll between origin and bottom
        self.grid.scroll_down(&region, lines);
        self.mark_fully_damaged();
    }

    /// Scroll screen up
    ///
    /// Text moves up; clear at top
    /// Expects origin to be in scroll range.
    #[inline]
    fn scroll_up_relative(&mut self, origin: Line, mut lines: usize) {
        trace!("Scrolling up relative: origin={origin}, lines={lines}");

        lines = cmp::min(lines, (self.scroll_region.end - self.scroll_region.start).0 as usize);

        let region = origin..self.scroll_region.end;

        // Scroll selection.
        self.selection = self.selection.take().and_then(|s| s.rotate(self, &region, lines as i32));

        let history = self.grid.history_size();
        self.grid.scroll_up(&region, lines);

        // Kaava P7: xterm.js saves an absolute line: lines going into the history take the saved
        // cursor up with them (it may then be above the screen). Once the history is full,
        // `ybase` stays and so does the saved line.
        if self.config.xterm_js {
            let added = self.grid.history_size().saturating_sub(history);
            // Kaava P28: no further than the floor.
            self.grid.saved_cursor.point.line = saved_line_up(self.grid.saved_cursor.point.line, added);
        }

        // Scroll vi mode cursor.
        let viewport_top = Line(-(self.grid.display_offset() as i32));
        let top = if region.start == 0 { viewport_top } else { region.start };
        let line = &mut self.vi_mode_cursor.point.line;
        if (top <= *line) && region.end > *line {
            *line = cmp::max(*line - lines, top);
        }
        self.mark_fully_damaged();
    }

    fn deccolm(&mut self)
    where
        T: EventListener,
    {
        // Setting 132 column font makes no sense, but run the other side effects.
        // Clear scrolling region.
        self.set_scrolling_region(1, None);

        // Clear grid.
        self.grid.reset_region(..);
        self.mark_fully_damaged();
    }

    #[inline]
    pub fn exit(&mut self)
    where
        T: EventListener,
    {
        self.event_proxy.send_event(Event::Exit);
    }

    /// Toggle the vi mode.
    #[inline]
    pub fn toggle_vi_mode(&mut self)
    where
        T: EventListener,
    {
        self.mode ^= TermMode::VI;

        if self.mode.contains(TermMode::VI) {
            let display_offset = self.grid.display_offset() as i32;
            if self.grid.cursor.point.line > self.bottommost_line() - display_offset {
                // Move cursor to top-left if terminal cursor is not visible.
                let point = Point::new(Line(-display_offset), Column(0));
                self.vi_mode_cursor = ViModeCursor::new(point);
            } else {
                // Reset vi mode cursor position to match primary cursor.
                self.vi_mode_cursor = ViModeCursor::new(self.grid.cursor.point);
            }
        }

        // Update UI about cursor blinking state changes.
        self.event_proxy.send_event(Event::CursorBlinkingChange);
    }

    /// Move vi mode cursor.
    #[inline]
    pub fn vi_motion(&mut self, motion: ViMotion)
    where
        T: EventListener,
    {
        // Require vi mode to be active.
        if !self.mode.contains(TermMode::VI) {
            return;
        }

        // Move cursor.
        self.vi_mode_cursor = self.vi_mode_cursor.motion(self, motion);
        self.vi_mode_recompute_selection();
    }

    /// Move vi cursor to a point in the grid.
    #[inline]
    pub fn vi_goto_point(&mut self, point: Point)
    where
        T: EventListener,
    {
        // Move viewport to make point visible.
        self.scroll_to_point(point);

        // Move vi cursor to the point.
        self.vi_mode_cursor.point = point;

        self.vi_mode_recompute_selection();
    }

    /// Update the active selection to match the vi mode cursor position.
    #[inline]
    fn vi_mode_recompute_selection(&mut self) {
        // Require vi mode to be active.
        if !self.mode.contains(TermMode::VI) {
            return;
        }

        // Update only if non-empty selection is present.
        if let Some(selection) = self.selection.as_mut().filter(|s| !s.is_empty()) {
            selection.update(self.vi_mode_cursor.point, Side::Left);
            selection.include_all();
        }
    }

    /// Scroll display to point if it is outside of viewport.
    pub fn scroll_to_point(&mut self, point: Point)
    where
        T: EventListener,
    {
        let display_offset = self.grid.display_offset() as i32;
        let screen_lines = self.grid.screen_lines() as i32;

        if point.line < -display_offset {
            let lines = point.line + display_offset;
            self.scroll_display(Scroll::Delta(-lines.0));
        } else if point.line >= (screen_lines - display_offset) {
            let lines = point.line + display_offset - screen_lines + 1i32;
            self.scroll_display(Scroll::Delta(-lines.0));
        }
    }

    /// Jump to the end of a wide cell.
    pub fn expand_wide(&self, mut point: Point, direction: Direction) -> Point {
        let flags = self.grid[point.line][point.column].flags;

        match direction {
            Direction::Right if flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) => {
                point.column = Column(1);
                point.line += 1;
            },
            Direction::Right if flags.contains(Flags::WIDE_CHAR) => {
                point.column = cmp::min(point.column + 1, self.last_column());
            },
            Direction::Left if flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) => {
                if flags.contains(Flags::WIDE_CHAR_SPACER) {
                    point.column -= 1;
                }

                let prev = point.sub(self, Boundary::Grid, 1);
                if self.grid[prev].flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                    point = prev;
                }
            },
            _ => (),
        }

        point
    }

    #[inline]
    pub fn semantic_escape_chars(&self) -> &str {
        &self.config.semantic_escape_chars
    }

    #[cfg(test)]
    pub(crate) fn set_semantic_escape_chars(&mut self, semantic_escape_chars: &str) {
        self.config.semantic_escape_chars = semantic_escape_chars.into();
    }

    /// Active terminal cursor style.
    ///
    /// While vi mode is active, this will automatically return the vi mode cursor style.
    #[inline]
    pub fn cursor_style(&self) -> CursorStyle {
        let cursor_style = self.cursor_style.unwrap_or(self.config.default_cursor_style);

        if self.mode.contains(TermMode::VI) {
            self.config.vi_mode_cursor_style.unwrap_or(cursor_style)
        } else {
            cursor_style
        }
    }

    pub fn colors(&self) -> &Colors {
        &self.colors
    }

    /// Insert a linebreak at the current cursor position.
    #[inline]
    fn wrapline(&mut self)
    where
        T: EventListener,
    {
        if !self.mode.contains(TermMode::LINE_WRAP) {
            return;
        }

        trace!("Wrapping input");

        self.grid.cursor_cell().flags.insert(Flags::WRAPLINE);

        if self.grid.cursor.point.line + 1 >= self.scroll_region.end {
            self.linefeed();
        } else {
            self.damage_cursor();
            self.grid.cursor.point.line += 1;
        }
        // Kaava P7: the row wrapped into continues the one above (xterm.js's `isWrapped`).
        let line = self.grid.cursor.point.line;
        self.grid[line].set_wrapped(true);

        self.grid.cursor.point.column = Column(0);
        self.grid.cursor.input_needs_wrap = false;
        self.damage_cursor();
    }

    /// Write `c` to the cell at the cursor position.
    ///
    /// Kaava P12: with `written` added to the pen's flags (P6's `WRITTEN`, P7's `ZERO_WIDTH`), so
    /// the cell is indexed once.
    #[inline(always)]
    fn write_at_cursor(&mut self, c: char, written: Flags) {
        let c = if self.config.xterm_js {
            // Kaava P11: the mapping in use; xterm.js's DEC graphics set leaves `_` as it is.
            // Kaava P22: its tables (`StandardCharset::xterm_map`), the national sets too.
            if self.charset == StandardCharset::Ascii { c } else { self.charset.xterm_map(c) }
        } else {
            self.grid.cursor.charsets[self.active_charset].map(c)
        };
        let fg = self.grid.cursor.template.fg;
        let bg = self.grid.cursor.template.bg;
        let flags = self.grid.cursor.template.flags;
        let extra = self.grid.cursor.template.extra.clone();

        let mut cursor_cell = self.grid.cursor_cell();

        // Clear all related cells when overwriting a fullwidth cell.
        if cursor_cell.flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) {
            // Remove wide char and spacer.
            let wide = cursor_cell.flags.contains(Flags::WIDE_CHAR);
            let point = self.grid.cursor.point;
            if self.config.xterm_js {
                // Kaava P7: as xterm.js's `print`, writing a cell changes no other: printing into
                // a first half leaves the second one a zero-width null cell, and a print run's
                // start nulls a first half left of the cursor (Kaava P16, `xterm_print_start`).
            } else if wide && point.column < self.last_column() {
                self.grid[point.line][point.column + 1].flags.remove(Flags::WIDE_CHAR_SPACER);
            } else if point.column > 0 {
                self.grid[point.line][point.column - 1].clear_wide();
            }

            // Remove leading spacers.
            if point.column <= 1 && point.line != self.topmost_line() {
                let column = self.last_column();
                self.grid[point.line - 1i32][column].flags.remove(Flags::LEADING_WIDE_CHAR_SPACER);
            }

            cursor_cell = self.grid.cursor_cell();
        }

        cursor_cell.c = c;
        cursor_cell.fg = fg;
        cursor_cell.bg = bg;
        cursor_cell.flags = flags | written;
        cursor_cell.extra = extra;
    }

    /// Kaava P15: the SGR attributes that touch xterm.js's `extended` (`charAttributes`,
    /// `_processUnderline`, `_processSGR0`, `_extractColor`); `true` when handled here.
    fn xterm_attribute(&mut self, attr: &Attr) -> bool {
        let style = match attr {
            Attr::Underline => 1,
            Attr::DoubleUnderline => 2,
            Attr::Undercurl => 3,
            Attr::DottedUnderline => 4,
            Attr::DashedUnderline => 5,
            Attr::CancelUnderline => 0,
            // SGR 58: the colour only; `HAS_EXTENDED` is not updated.
            Attr::UnderlineColor(Some(color)) => {
                self.xpen.underline_color = Some(*color);
                self.apply_xterm_pen();
                return true;
            },
            // SGR 59 sets `underlineColor` to -1, which xterm.js 6.0.0 then reads as the colour
            // mode RGB with the colour 0xFFFFFF: a white underline.
            Attr::UnderlineColor(None) => {
                self.xpen.underline_color = Some(Color::Spec(Rgb { r: 255, g: 255, b: 255 }));
                self.xpen.update_extended();
                self.apply_xterm_pen();
                return true;
            },
            // SGR 0: `fg` and `bg` to the defaults (the template's part), and in `extended` the
            // underline style and colour, not the link.
            Attr::Reset => {
                let template = &mut self.grid.cursor.template;
                template.fg = Color::Named(NamedColor::Foreground);
                template.bg = Color::Named(NamedColor::Background);
                template.flags = Flags::empty();
                self.xpen.underline = false;
                self.xpen.style = 0;
                self.xpen.underline_color = None;
                self.xpen.update_extended();
                self.apply_xterm_pen();
                return true;
            },
            _ => return false,
        };
        self.xpen.underline = style != 0;
        self.xpen.style = style;
        self.xpen.update_extended();
        self.apply_xterm_pen();
        true
    }

    /// Kaava P16: xterm.js's ICH and DCH (`insertChars` / `deleteChars`: `_restrictCursor`, which
    /// ends a pending wrap, then `BufferLine.insertCells` / `deleteCells` over the whole row, which
    /// on the alternate screen can be longer than the screen). The cells move with their combined
    /// strings (`setCell`); a wide char cut at the cursor, at the row's end (ICH) or at the cursor
    /// after the shift (DCH, either half) becomes an erased cell. Upstream's DCH kept the row's
    /// last cell when the deletion reached the end.
    fn xterm_shift_cells(&mut self, count: usize, insert: bool) {
        self.grid.cursor.input_needs_wrap = false;
        let fill: Cell = self.grid.cursor.template.bg.into();
        let point = self.grid.cursor.point;
        xterm_shift_row(&mut self.grid[point.line], point.column.0, count, insert, fill);
        let line = point.line.0 as usize;
        self.damage.damage_line(line, 0, self.columns() - 1);
    }

    /// Kaava P21: xterm.js's SL / SR (`scrollLeft` / `scrollRight`: `deleteCells` / `insertCells`
    /// at column 0) and DECIC / DECDC (`insertColumns` / `deleteColumns`: at the cursor's `x`,
    /// which is past the last column while a wrap is pending, and which the row's length then
    /// wraps), on every row of the scroll region, each row's `isWrapped` ended. Nothing outside
    /// the region; the cursor stays (a pending wrap too).
    fn xterm_shift_columns(&mut self, count: usize, insert: bool, at_cursor: bool) {
        let cursor = &self.grid.cursor;
        let line = cursor.point.line;
        if line < self.scroll_region.start || line >= self.scroll_region.end {
            return;
        }
        let x = if at_cursor { cursor.point.column.0 + usize::from(cursor.input_needs_wrap) } else { 0 };
        let fill: Cell = cursor.template.bg.into();
        for y in self.scroll_region.start.0..self.scroll_region.end.0 {
            let row = &mut self.grid[Line(y)];
            xterm_shift_row(row, x, count, insert, fill.clone());
            row.set_wrapped(false);
        }
        self.mark_fully_damaged();
    }
}

/// Kaava P16 / P21: xterm.js's `BufferLine.insertCells` / `deleteCells` of `count` (at least 1)
/// cells at `x` (taken modulo the row's length), over the whole row.
fn xterm_shift_row(row: &mut Row<Cell>, x: usize, count: usize, insert: bool, fill: Cell) {
    {
        let len = row.len();
        let pos = x % len;
        let n = count.max(1);
        let wide = |row: &Row<Cell>, x: usize| row[Column(x)].flags.contains(Flags::WIDE_CHAR);
        let set = |row: &mut Row<Cell>, to: usize, from: usize| {
            let cell = row[Column(from)].clone();
            if let Some(marks) = cell.zerowidth().filter(|m| !m.is_empty()) {
                let chars: Vec<char> = std::iter::once(cell.c).chain(marks.iter().copied()).collect();
                row.set_combined(to, chars);
            }
            row[Column(to)] = cell;
        };
        if insert {
            if pos > 0 && wide(row, pos - 1) {
                row[Column(pos - 1)] = fill.clone();
            }
            if n < len - pos {
                for i in (0..len - pos - n).rev() {
                    set(row, pos + n + i, pos + i);
                }
                for i in 0..n {
                    row[Column(pos + i)] = fill.clone();
                }
            } else {
                for i in pos..len {
                    row[Column(i)] = fill.clone();
                }
            }
            if wide(row, len - 1) {
                row[Column(len - 1)] = fill;
            }
        } else {
            if n < len - pos {
                for i in 0..len - pos - n {
                    set(row, pos + i, pos + n + i);
                }
                for i in len - n..len {
                    row[Column(i)] = fill.clone();
                }
            } else {
                for i in pos..len {
                    row[Column(i)] = fill.clone();
                }
            }
            if pos > 0 && wide(row, pos - 1) {
                row[Column(pos - 1)] = fill.clone();
            }
            let at = &row[Column(pos)];
            if at.flags.contains(Flags::WIDE_CHAR_SPACER) && !at.flags.contains(Flags::WRITTEN) {
                row[Column(pos)] = fill;
            }
        }
    }
}

impl<T> Term<T> {

    /// Kaava P16: the check xterm.js's `print` makes before its loop, once a print run: with a wide
    /// char left of the cursor (`x - 1`, xterm.js's `x` being past the last column while a wrap is
    /// pending), its first half becomes a null cell with the pen. Within a run the cell left of the
    /// cursor is the one just written, except where autowrap is off and the cursor was put back on
    /// the last column; there the first half stays.
    fn xterm_print_start(&mut self) {
        let point = self.grid.cursor.point;
        let x = point.column.0 + usize::from(self.grid.cursor.input_needs_wrap);
        if x == 0 || x > self.grid[point.line].len() {
            return;
        }
        if self.grid[point.line][Column(x - 1)].flags.contains(Flags::WIDE_CHAR) {
            let mut null = self.grid.cursor.template.clone();
            null.flags.remove(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            null.c = ' ';
            null.set_zerowidth(&[]);
            self.grid[point.line][Column(x - 1)] = null;
        }
    }

    /// Kaava P16: xterm.js's `_moveCursor` (CUF, CUB, HPR) sets the cursor with `_setCursor`,
    /// which in origin mode adds the scroll region's top to the row it is given, an absolute one
    /// here: the cursor goes that many rows down, kept in the region (as `goto`).
    fn xterm_origin_move(&mut self)
    where
        T: EventListener,
    {
        if self.config.xterm_js && self.mode.contains(TermMode::ORIGIN) {
            let point = self.grid.cursor.point;
            self.goto(point.line.0, point.column.0);
        }
    }

    /// Kaava P7: the private modes xterm.js 6.0.0 treats otherwise; `true` when handled here.
    fn xterm_private_mode(&mut self, mode: PrivateMode, set: bool) -> bool
    where
        T: EventListener,
    {
        match (mode, set) {
            // xterm.js 6 supports no UTF-8 mouse encoding, and `?12` sets its `cursorBlink`
            // option, not the application's cursor style.
            (PrivateMode::Named(NamedPrivateMode::Utf8Mouse | NamedPrivateMode::BlinkingCursor), _) => true,
            // DECOM homes the cursor when reset too.
            (PrivateMode::Named(NamedPrivateMode::Origin), false) => {
                self.mode.remove(TermMode::ORIGIN);
                self.goto(0, 0);
                true
            },
            (PrivateMode::Unknown(45), on) => {
                self.reverse_wrap = on;
                true
            },
            // Kaava P22: X10 mouse (`?9`), one protocol of xterm.js's, which any reset ends.
            (PrivateMode::Unknown(9), on) => {
                self.mode.remove(TermMode::MOUSE_MODE);
                if on {
                    self.mode.insert(TermMode::MOUSE_X10);
                }
                true
            },
            // Kaava P22: DECANM set (`?2h`) designates the default set as G0-G3 (xterm.js's
            // `setModePrivate` case 2); reset does nothing.
            (PrivateMode::Unknown(2), on) => {
                if on {
                    for index in [CharsetIndex::G0, CharsetIndex::G1, CharsetIndex::G2, CharsetIndex::G3] {
                        self.configure_charset(index, StandardCharset::Ascii);
                    }
                }
                true
            },
            // Kaava P14: DECNKM is the application keypad (`applicationKeypad`), as DECKPAM.
            (PrivateMode::Unknown(66), on) => {
                self.mode.set(TermMode::APP_KEYPAD, on);
                true
            },
            // `?1048`: save and restore the cursor.
            (PrivateMode::Unknown(1048), true) => {
                self.save_cursor_position();
                true
            },
            (PrivateMode::Unknown(1048), false) => {
                self.restore_cursor_position();
                true
            },
            // `?47` / `?1047`: the alternate screen without saving the cursor; leaving it keeps
            // the cursor (and pen) where it was on the alternate screen.
            (PrivateMode::Unknown(47 | 1047), true) => {
                if !self.mode.contains(TermMode::ALT_SCREEN) {
                    let saved = self.grid.saved_cursor.clone();
                    let (charset, pen, overflow) = (self.saved_charset[0], self.saved_pen[0], self.saved_overflow[0]);
                    self.swap_alt();
                    self.inactive_grid.saved_cursor = saved;
                    (self.saved_charset[0], self.saved_pen[0], self.saved_overflow[0]) = (charset, pen, overflow);
                }
                true
            },
            (PrivateMode::Unknown(47 | 1047), false) => {
                if self.mode.contains(TermMode::ALT_SCREEN) {
                    let cursor = self.grid.cursor.clone();
                    self.swap_alt();
                    self.grid.cursor = cursor;
                }
                true
            },
            _ => false,
        }
    }

    /// Kaava P7: xterm.js's `cursorUp` stops at the scroll region's top, from inside or below it.
    fn xterm_up_to_margin(&self, lines: usize) -> usize {
        let diff = self.grid.cursor.point.line.0 - self.scroll_region.start.0;
        if self.config.xterm_js && diff >= 0 { cmp::min(diff as usize, lines) } else { lines }
    }

    /// Kaava P7: xterm.js's `cursorDown` stops at the scroll region's bottom, from inside or above.
    fn xterm_down_to_margin(&self, lines: usize) -> usize {
        let diff = self.scroll_region.end.0 - 1 - self.grid.cursor.point.line.0;
        if self.config.xterm_js && diff >= 0 { cmp::min(diff as usize, lines) } else { lines }
    }

    /// Kaava P7: the end of an xterm.js print run (`InputHandler.print` returns at the next control
    /// or sequence, and at the end of the data it was given): a wide char's second half left
    /// under the cursor without its first half becomes a null cell with the pen.
    pub fn end_print_run(&mut self) {
        if !std::mem::take(&mut self.printing) || !self.config.xterm_js || self.grid.cursor.input_needs_wrap {
            return;
        }
        // Kaava P12: the cell first, the pen only when it is needed (a clone takes a reference).
        let point = self.grid.cursor.point;
        let flags = self.grid[point.line][point.column].flags;
        if flags.contains(Flags::WIDE_CHAR_SPACER) && !flags.contains(Flags::WRITTEN) {
            let mut null = self.grid.cursor.template.clone();
            null.flags.remove(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
            null.c = ' ';
            null.set_zerowidth(&[]);
            *self.grid.cursor_cell() = null;
        }
    }

    /// Kaava P21: ED's whole rows `[start, end)` of the screen (`_resetBufferLine`): reset, or with
    /// DECSED (`respectProtect`) every cell but the protected ones erased, the row's combined
    /// strings kept (`fill` with `respectProtect` leaves them) and its `isWrapped` ended.
    fn xterm_reset_rows(&mut self, start: i32, end: i32) {
        if start >= end {
            return;
        }
        if !self.selective {
            self.grid.reset_region(Line(start)..Line(end));
            return;
        }
        let bg = self.grid.cursor.template.bg;
        for y in start..end {
            let row = &mut self.grid[Line(y)];
            for x in 0..row.len() {
                if !row[Column(x)].flags.contains(Flags::PROTECTED) {
                    row[Column(x)] = bg.into();
                }
            }
            row.set_wrapped(false);
        }
    }

    /// Kaava P7: xterm.js's `BufferLine.replaceCells` erases `[start, end)` of a row and also the
    /// other half of a wide char cut at either end: the first half left of `start` becomes a null
    /// cell, and so does the cell at `end` after a first half at `end - 1` (a spacer then has
    /// width 1). Erases `[start, end)` too.
    fn xterm_erase(&mut self, line: Line, start: usize, end: usize) {
        let bg = self.grid.cursor.template.bg;
        let cols = self.grid.columns();
        let xterm = self.config.xterm_js;
        let row = &mut self.grid[line];
        // Kaava P21: `replaceCells` with `respectProtect` (DECSED / DECSEL): protected cells stay,
        // and a cut wide char is nulled only where its cell is not protected.
        if self.selective {
            let protected = |row: &Row<Cell>, x: usize| row[Column(x)].flags.contains(Flags::PROTECTED);
            let wide = |row: &Row<Cell>, x: usize| row[Column(x)].flags.contains(Flags::WIDE_CHAR);
            if start > 0 && start <= row.len() && wide(row, start - 1) && !protected(row, start - 1) {
                row[Column(start - 1)] = bg.into();
            }
            if end > 0 && end < row.len() && wide(row, end - 1) && !protected(row, end) {
                row[Column(end)] = bg.into();
            }
            for x in start..cmp::min(end, row.len()) {
                if !protected(row, x) {
                    row[Column(x)] = bg.into();
                }
            }
            return;
        }
        let cut_left = xterm && start > 0 && start <= cols && row[Column(start - 1)].flags.contains(Flags::WIDE_CHAR);
        // (`end < this.length`: on the alternate screen a row may be longer than the screen.)
        let cut_right = xterm && end > 0 && end < row.len() && row[Column(end - 1)].flags.contains(Flags::WIDE_CHAR);
        // Kaava P24: without rewriting the cells past `occ` that are already the fill.
        row.fill_range(start, end, &bg.into());
        if cut_left {
            row[Column(start - 1)] = bg.into();
        }
        if cut_right {
            row[Column(end)] = bg.into();
        }
    }

    /// Kaava P7: xterm.js's print of a zero-width character that joins nothing: a cell of width 0
    /// with content (`ZERO_WIDTH`), and the cursor moves on by one. With a wrap pending, xterm.js writes past the
    /// row's end, which shows nothing.
    fn print_zero_width(&mut self, c: char)
    where
        T: EventListener,
    {
        self.join_width = 0;
        if self.grid.cursor.input_needs_wrap {
            // Kaava P23: at `x == cols` it is written past the row (nothing shows) and `x` becomes
            // `cols + 1`; from there, `x + 0 > cols`: it wraps as any char would (with autowrap
            // off, `x` goes back to the last column) and is printed there.
            if !self.overflow() {
                self.xoverflow = Some(self.grid.cursor.point);
                return;
            }
            self.xoverflow = None;
            if self.mode.contains(TermMode::LINE_WRAP) {
                self.wrapline();
            } else {
                self.grid.cursor.input_needs_wrap = false;
            }
        }
        self.write_at_cursor(c, Flags::WRITTEN | Flags::ZERO_WIDTH);
        if self.grid.cursor.point.column + 1 < self.columns() {
            self.grid.cursor.point.column += 1;
        } else {
            self.grid.cursor.input_needs_wrap = true;
        }
    }

    #[inline]
    fn damage_cursor(&mut self) {
        // The normal cursor coordinates are always in viewport.
        let point =
            Point::new(self.grid.cursor.point.line.0 as usize, self.grid.cursor.point.column);
        self.damage.damage_point(point);
    }

    #[inline]
    fn set_keyboard_mode(&mut self, mode: TermMode, apply: KeyboardModesApplyBehavior) {
        let active_mode = self.mode & TermMode::KITTY_KEYBOARD_PROTOCOL;
        self.mode &= !TermMode::KITTY_KEYBOARD_PROTOCOL;
        let new_mode = match apply {
            KeyboardModesApplyBehavior::Replace => mode,
            KeyboardModesApplyBehavior::Union => active_mode.union(mode),
            KeyboardModesApplyBehavior::Difference => active_mode.difference(mode),
        };
        trace!("Setting keyboard mode to {new_mode:?}");
        self.mode |= new_mode;
    }
}

impl<T> Dimensions for Term<T> {
    #[inline]
    fn columns(&self) -> usize {
        self.grid.columns()
    }

    #[inline]
    fn screen_lines(&self) -> usize {
        self.grid.screen_lines()
    }

    #[inline]
    fn total_lines(&self) -> usize {
        self.grid.total_lines()
    }
}

impl<T: EventListener> Handler for Term<T> {
    /// A character to be displayed.
    #[inline(never)]
    fn input(&mut self, c: char) {
        if !mem::replace(&mut self.printing, true) && self.config.xterm_js {
            self.xterm_print_start();
        }
        // Number of cells the char will occupy (Kaava P3: the configured width function).
        // Kaava P12: printable ASCII is one cell in every width table, without the indirect call.
        let width = if (' '..='~').contains(&c) {
            1
        } else {
            match (self.config.char_width)(c) {
                Some(width) => width,
                None => return,
            }
        };

        // Kaava P13: xterm.js's `print` adds the cursor's line to the pen's link, for every char
        // and before the char wraps.
        if self.config.xterm_js && self.xpen.link.is_some() {
            self.link_print_line();
        }

        // Kaava P7: as xterm.js 6 (`InputHandler.print`, unicode11 `charProperties`), a
        // zero-width character joins the cell printed just before it, and only that one: with
        // nothing printed since the last control or sequence, it takes a cell of its own (width
        // 0, with content), and the next one joins nothing either.
        if width == 0 && self.config.xterm_js && self.join_width == 0 {
            self.print_zero_width(c);
            return;
        }
        if width > 0 {
            self.join_width = width;
            // Kaava P23: it wraps from `cols + 1` as from `cols`.
            self.xoverflow = None;
        }

        // Handle zero-width characters.
        if width == 0 {
            // Get previous column.
            let mut column = self.grid.cursor.point.column;
            if !self.grid.cursor.input_needs_wrap {
                column.0 = column.saturating_sub(1);
            }

            // Put zerowidth characters over first fullwidth character cell.
            let line = self.grid.cursor.point.line;
            if self.grid[line][column].flags.contains(Flags::WIDE_CHAR_SPACER) {
                column.0 = column.saturating_sub(1);
            }

            self.grid[line][column].push_zerowidth(c);
            // Kaava P16: and the cell's width becomes the joined width, the preceding char's
            // (which differs from the cell's only when that char was not printed: a wide char that
            // did not fit with autowrap off).
            if self.config.xterm_js {
                let cell = &mut self.grid[line][column];
                cell.flags.set(Flags::WIDE_CHAR, self.join_width == 2);
            }
            // Kaava P7: xterm.js keeps the combined string by column (`addCodepointToCell`).
            // Kaava P19: appended to in place when it holds the cell's string so far.
            let cell = &self.grid[line][column];
            let marks = cell.zerowidth().unwrap_or_default();
            let n = marks.len();
            let (base, prev) = (cell.c, if n >= 2 { marks[n - 2] } else { cell.c });
            if !self.grid[line].push_combined(column.0, base, n + 1, prev, c) {
                let cell = &self.grid[line][column];
                let chars: Vec<char> = std::iter::once(cell.c).chain(cell.zerowidth().unwrap_or_default().iter().copied()).collect();
                self.grid[line].set_combined(column.0, chars);
            }
            return;
        }

        // Move cursor to next line.
        if self.grid.cursor.input_needs_wrap {
            self.wrapline();
        }

        // If in insert mode, first shift cells to the right.
        let columns = self.columns();
        if self.mode.contains(TermMode::INSERT) && self.grid.cursor.point.column + width < columns {
            let line = self.grid.cursor.point.line;
            let col = self.grid.cursor.point.column;
            let row = &mut self.grid[line][..];

            for col in (col.0..(columns - width)).rev() {
                row.swap(col + width, col);
            }
        }

        if width == 1 {
            self.write_at_cursor(c, Flags::WRITTEN);
        } else {
            if self.grid.cursor.point.column + 1 >= columns {
                if self.mode.contains(TermMode::LINE_WRAP) {
                    // Insert placeholder before wide char if glyph does not fit in this row.
                    self.grid.cursor.template.flags.insert(Flags::LEADING_WIDE_CHAR_SPACER);
                    self.write_at_cursor(' ', Flags::empty());
                    self.grid.cursor.template.flags.remove(Flags::LEADING_WIDE_CHAR_SPACER);
                    let (column, history) = (self.grid.cursor.point.column, self.grid.history_size());
                    self.wrapline();
                    // Kaava P7: xterm.js nulls the old row's last cell after the scroll. On a
                    // one-row screen whose history cannot grow, the scroll recycled that very row
                    // as the new one, so the null (with the pen) lands in the new row.
                    if self.config.xterm_js && self.screen_lines() == 1 && self.grid.history_size() == history && history == 0 {
                        let mut null = self.grid.cursor.template.clone();
                        null.c = ' ';
                        self.grid[Line(0)][column] = null;
                    }
                } else {
                    // Kaava P16: xterm.js puts the cursor on the last column and skips the char
                    // (`x = cols - 1`, "FIXME: check for xterm behavior").
                    if self.config.xterm_js {
                        self.grid.cursor.point.column = Column(columns - 1);
                        self.grid.cursor.input_needs_wrap = false;
                        return;
                    }
                    // Prevent out of bounds crash when linewrapping is disabled.
                    self.grid.cursor.input_needs_wrap = true;
                    return;
                }
            }

            // Write full width glyph to current cursor cell.
            self.grid.cursor.template.flags.insert(Flags::WIDE_CHAR);
            self.write_at_cursor(c, Flags::WRITTEN);
            self.grid.cursor.template.flags.remove(Flags::WIDE_CHAR);

            // Write spacer to cell following the wide glyph.
            self.grid.cursor.point.column += 1;
            self.grid.cursor.template.flags.insert(Flags::WIDE_CHAR_SPACER);
            self.write_at_cursor(' ', Flags::empty());
            self.grid.cursor.template.flags.remove(Flags::WIDE_CHAR_SPACER);
        }

        if self.grid.cursor.point.column + 1 < columns {
            self.grid.cursor.point.column += 1;
        } else {
            self.grid.cursor.input_needs_wrap = true;
        }
    }

    /// Kaava P12: a run of printable ASCII, cell by cell as [`Handler::input`] prints each char,
    /// without its per-char dispatch: with `Config::xterm_js`, outside insert mode, a char goes
    /// straight into its cell unless a wrap is pending or the cell is half of a wide char (those
    /// take `input`).
    fn input_ascii(&mut self, s: &str) {
        // Kaava P23: a print wraps from `cols + 1` as from `cols`.
        self.xoverflow = None;
        if !self.config.xterm_js || self.mode.contains(TermMode::INSERT) {
            for c in s.chars() {
                self.input(c);
            }
            return;
        }
        let bytes = s.as_bytes();
        let cols = self.columns();
        // Kaava P16: a print run's start (see `xterm_print_start`).
        if !self.printing {
            self.xterm_print_start();
        }
        let mut i = 0;
        while i < bytes.len() {
            if self.grid.cursor.input_needs_wrap {
                self.input(bytes[i] as char);
                i += 1;
                continue;
            }
            if self.xpen.link.is_some() {
                // Kaava P13: every char of the run until the row ends prints on this line.
                self.link_print_line();
            }
            let template = &self.grid.cursor.template;
            let (fg, bg, flags, extra) = (template.fg, template.bg, template.flags | Flags::WRITTEN, template.extra.clone());
            let charset = self.charset;
            let point = self.grid.cursor.point;
            let row = &mut self.grid[point.line];
            let mut col = point.column.0;
            let mut wrap = false;
            let first = i;
            while i < bytes.len() {
                let cell = &mut row[Column(col)];
                if cell.flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER) {
                    break;
                }
                let c = bytes[i] as char;
                cell.c = if charset == StandardCharset::Ascii { c } else { charset.xterm_map(c) };
                cell.fg = fg;
                cell.bg = bg;
                cell.flags = flags;
                cell.extra = extra.clone();
                i += 1;
                if col + 1 < cols {
                    col += 1;
                } else {
                    wrap = true;
                    break;
                }
            }
            self.grid.cursor.point.column = Column(col);
            self.grid.cursor.input_needs_wrap = wrap;
            // Kaava P16: a char written makes this a print run (and the join state its width);
            // stopped at the first one, nothing changed.
            if i > first {
                self.printing = true;
                self.join_width = 1;
            }
            // Stopped at half of a wide char: that one char the slow way.
            if !wrap && i < bytes.len() {
                self.input(bytes[i] as char);
                i += 1;
            }
        }
    }

    /// Kaava P7: xterm.js's DECSTR (`InputHandler.softReset`): the cursor shown, the scroll region
    /// the screen, the pen, the modes of `CoreService` (not the mouse's, not the screen), the
    /// character sets, and the saved cursor at the top left with the default pen.
    fn soft_reset(&mut self) {
        if !self.config.xterm_js {
            return;
        }
        self.mode.insert(TermMode::SHOW_CURSOR | TermMode::LINE_WRAP);
        self.mode.remove(
            TermMode::APP_CURSOR
                | TermMode::APP_KEYPAD
                | TermMode::BRACKETED_PASTE
                | TermMode::FOCUS_IN_OUT
                | TermMode::ORIGIN
                | TermMode::INSERT,
        );
        self.reverse_wrap = false;
        self.cursor_style = None;
        self.scroll_region = Line(0)..Line(self.screen_lines() as i32);
        self.grid.cursor.template = Cell::default();
        self.set_charsets(Default::default());
        self.active_charset = Default::default();
        self.charset = StandardCharset::Ascii;
        self.saved_charset[self.buffer_index()] = StandardCharset::Ascii;
        // Kaava P23: `savedX = 0`.
        self.saved_overflow[self.buffer_index()] = false;
        // Kaava P15: `DEFAULT_ATTR_DATA.clone()`, saved too.
        self.xpen = XtermPen::default();
        self.saved_pen[self.buffer_index()] = (false, false);
        let mut saved = self.grid.cursor.clone();
        saved.point = Point::new(Line(0), Column(0));
        saved.input_needs_wrap = false;
        self.grid.saved_cursor = saved;
    }

    #[inline]
    fn reset_join_state(&mut self) {
        self.last_join_width = mem::take(&mut self.join_width);
        self.end_print_run();
    }

    /// Kaava P11: xterm.js's REP (`InputHandler.repeatPrecedingCharacter`): only right after a
    /// print (its parser's join state), it prints the whole string of the cell `x - width` on the
    /// cursor's row (xterm.js's `x` is past the last column with a wrap pending), `count` times,
    /// as one print run. Anything but a print in between, a cell with no content: nothing.
    fn repeat_preceding_char(&mut self, count: usize) -> bool {
        if !self.config.xterm_js {
            return false;
        }
        let width = mem::take(&mut self.last_join_width);
        let cursor = &self.grid.cursor;
        let x = cursor.point.column.0 + usize::from(cursor.input_needs_wrap);
        let Some(x) = x.checked_sub(width).filter(|_| width > 0) else {
            return true;
        };
        let cell = &self.grid[cursor.point.line][Column(x)];
        if !cell.flags.contains(Flags::WRITTEN) {
            return true;
        }
        let text: Vec<char> = std::iter::once(cell.c).chain(cell.zerowidth().unwrap_or_default().iter().copied()).collect();
        // The join state the run starts from: the preceding print's.
        self.join_width = width;
        for _ in 0..count {
            for &c in &text {
                self.input(c);
            }
        }
        self.end_print_run();
        self.join_width = 0;
        true
    }

    #[inline]
    fn decaln(&mut self) {
        trace!("Decalnning");

        // Kaava P25: with `Config::xterm_js`, xterm.js's `screenAlignmentPattern`: each `E` has
        // the pen's `fg` and `bg` (its colours and every SGR flag, DECSCA's protection included)
        // with a new, empty `extended` (an underline is single, with no colour, and no link);
        // `BufferLine.fill` covers the row's whole length and drops its combined strings; the
        // cursor goes home first (`_setCursor(0, 0)`: the region's top in origin mode).
        let mut fill = Cell { c: 'E', flags: Flags::WRITTEN, ..Cell::default() };
        if self.config.xterm_js {
            let template = &self.grid.cursor.template;
            let pen = Flags::BOLD
                | Flags::ITALIC
                | Flags::DIM
                | Flags::INVERSE
                | Flags::HIDDEN
                | Flags::STRIKEOUT
                | Flags::BLINK
                | Flags::OVERLINE
                | Flags::PROTECTED;
            fill.fg = template.fg;
            fill.bg = template.bg;
            fill.flags |= template.flags & pen;
            if self.xpen.underline {
                fill.flags |= Flags::UNDERLINE;
            }
        }
        // xterm.js fills `rows` lines from the cursor's, once homed: in origin mode from the
        // region's top, and the rows above it stay.
        let (xterm, columns) = (self.config.xterm_js, self.columns());
        if xterm {
            self.goto(0, 0);
        }
        let top = if xterm { self.grid.cursor.point.line.0 } else { 0 };
        for line in (top..self.screen_lines() as i32).map(Line) {
            let row = &mut self.grid[line];
            let len = if xterm { row.len() } else { columns };
            for column in 0..len {
                row[Column(column)] = fill.clone();
            }
            // Kaava P7: as xterm.js's `screenAlignmentPattern`.
            row.set_wrapped(false);
            if xterm {
                row.clear_combined();
            }
        }

        self.mark_fully_damaged();
    }

    #[inline]
    fn goto(&mut self, line: i32, col: usize) {
        let line = Line(line);
        let col = Column(col);

        trace!("Going to: line={line}, col={col}");
        let (y_offset, max_y) = if self.mode.contains(TermMode::ORIGIN) {
            (self.scroll_region.start, self.scroll_region.end - 1)
        } else {
            (Line(0), self.bottommost_line())
        };

        self.damage_cursor();
        // Kaava P7: xterm.js's `_restrictCursor` keeps an origin-mode cursor in the region.
        let min_y = if self.config.xterm_js { y_offset } else { Line(0) };
        self.grid.cursor.point.line = cmp::max(cmp::min(line + y_offset, max_y), min_y);
        self.grid.cursor.point.column = cmp::min(col, self.last_column());
        self.damage_cursor();
        self.grid.cursor.input_needs_wrap = false;
    }

    #[inline]
    fn goto_line(&mut self, line: i32) {
        trace!("Going to line: {line}");
        self.goto(line, self.grid.cursor.point.column.0)
    }

    #[inline]
    fn goto_col(&mut self, col: usize) {
        trace!("Going to column: {col}");
        self.goto(self.grid.cursor.point.line.0, col)
    }

    #[inline]
    fn scroll_left(&mut self, columns: usize) {
        if self.config.xterm_js {
            self.xterm_shift_columns(columns, false, false);
        }
    }

    #[inline]
    fn scroll_right(&mut self, columns: usize) {
        if self.config.xterm_js {
            self.xterm_shift_columns(columns, true, false);
        }
    }

    #[inline]
    fn insert_columns(&mut self, columns: usize) {
        if self.config.xterm_js {
            self.xterm_shift_columns(columns, true, true);
        }
    }

    #[inline]
    fn delete_columns(&mut self, columns: usize) {
        if self.config.xterm_js {
            self.xterm_shift_columns(columns, false, true);
        }
    }

    /// Kaava P21: xterm.js's `selectProtected`: 1 sets `BgFlags.PROTECTED` in the pen, 0 and 2
    /// clear it (SGR 0, DECSTR and RIS clear it too: a new `bg`; DECSC / DECRC keep it with `bg`).
    #[inline]
    fn set_character_protection(&mut self, ps: u16) {
        if self.config.xterm_js {
            match ps {
                1 => self.grid.cursor.template.flags.insert(Flags::PROTECTED),
                0 | 2 => self.grid.cursor.template.flags.remove(Flags::PROTECTED),
                _ => (),
            }
        }
    }

    /// Kaava P21: DECSED, xterm.js's `eraseInDisplay` with `respectProtect`.
    #[inline]
    fn selective_clear_screen(&mut self, mode: ansi::ClearMode) {
        if self.config.xterm_js {
            self.selective = true;
            self.clear_screen(mode);
            self.selective = false;
        }
    }

    /// Kaava P21: DECSEL, xterm.js's `eraseInLine` with `respectProtect`.
    #[inline]
    fn selective_clear_line(&mut self, mode: ansi::LineClearMode) {
        if self.config.xterm_js {
            self.selective = true;
            self.clear_line(mode);
            self.selective = false;
        }
    }

    #[inline]
    fn insert_blank(&mut self, count: usize) {
        if self.config.xterm_js {
            return self.xterm_shift_cells(count, true);
        }
        let cursor = &self.grid.cursor;
        let bg = cursor.template.bg;

        // Ensure inserting within terminal bounds
        let count = cmp::min(count, self.columns() - cursor.point.column.0);

        let source = cursor.point.column;
        let destination = cursor.point.column.0 + count;
        let num_cells = self.columns() - destination;

        let line = cursor.point.line;
        self.damage.damage_line(line.0 as usize, 0, self.columns() - 1);

        let row = &mut self.grid[line][..];

        for offset in (0..num_cells).rev() {
            row.swap(destination + offset, source.0 + offset);
        }

        // Cells were just moved out toward the end of the line;
        // fill in between source and dest with blanks.
        for cell in &mut row[source.0..destination] {
            *cell = bg.into();
        }
    }

    #[inline]
    fn move_up(&mut self, lines: usize) {
        trace!("Moving up: {lines}");

        let lines = self.xterm_up_to_margin(lines);
        let line = self.grid.cursor.point.line - lines;
        let column = self.grid.cursor.point.column;
        self.goto(line.0, column.0)
    }

    #[inline]
    fn move_down(&mut self, lines: usize) {
        trace!("Moving down: {lines}");

        let lines = self.xterm_down_to_margin(lines);
        let line = self.grid.cursor.point.line + lines;
        let column = self.grid.cursor.point.column;
        self.goto(line.0, column.0)
    }

    /// Kaava P16: xterm.js's `vPositionRelative` (VPR) is `_moveCursor(0, n)`: no margins (CUD
    /// stops at the scroll region's bottom), to the last row.
    #[inline]
    fn move_down_relative(&mut self, rows: usize) {
        if !self.config.xterm_js {
            return self.move_down(rows);
        }
        let point = self.grid.cursor.point;
        self.goto(point.line.0 + rows as i32, point.column.0);
        self.grid.cursor.input_needs_wrap = false;
    }

    #[inline]
    fn move_forward(&mut self, cols: usize) {
        trace!("Moving forward: {cols}");
        let last_column = cmp::min(self.grid.cursor.point.column + cols, self.last_column());

        let cursor_line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(cursor_line, self.grid.cursor.point.column.0, last_column.0);

        self.grid.cursor.point.column = last_column;
        self.grid.cursor.input_needs_wrap = false;
        self.xterm_origin_move();
    }

    #[inline]
    fn move_backward(&mut self, cols: usize) {
        trace!("Moving backward: {cols}");
        let column = self.grid.cursor.point.column.saturating_sub(cols);

        let cursor_line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(cursor_line, column, self.grid.cursor.point.column.0);

        self.grid.cursor.point.column = Column(column);
        self.grid.cursor.input_needs_wrap = false;
        self.xterm_origin_move();
    }

    #[inline]
    fn identify_terminal(&mut self, intermediate: Option<char>) {
        match intermediate {
            None => {
                trace!("Reporting primary device attributes");
                let text = String::from("\x1b[?6c");
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            Some('>') => {
                trace!("Reporting secondary device attributes");
                let version = version_number(env!("CARGO_PKG_VERSION"));
                let text = format!("\x1b[>0;{version};1c");
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            _ => debug!("Unsupported device attributes intermediate"),
        }
    }

    #[inline]
    fn report_keyboard_mode(&mut self) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Reporting active keyboard mode");
        let current_mode =
            self.keyboard_mode_stack.last().unwrap_or(&KeyboardModes::NO_MODE).bits();
        let text = format!("\x1b[?{current_mode}u");
        self.event_proxy.send_event(Event::PtyWrite(text));
    }

    #[inline]
    fn push_keyboard_mode(&mut self, mode: KeyboardModes) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Pushing `{mode:?}` keyboard mode into the stack");

        if self.keyboard_mode_stack.len() >= KEYBOARD_MODE_STACK_MAX_DEPTH {
            let removed = self.title_stack.remove(0);
            trace!(
                "Removing '{removed:?}' from bottom of keyboard mode stack that exceeds its \
                 maximum depth"
            );
        }

        self.keyboard_mode_stack.push(mode);
        self.set_keyboard_mode(mode.into(), KeyboardModesApplyBehavior::Replace);
    }

    #[inline]
    fn pop_keyboard_modes(&mut self, to_pop: u16) {
        if !self.config.kitty_keyboard {
            return;
        }

        trace!("Attempting to pop {to_pop} keyboard modes from the stack");
        let new_len = self.keyboard_mode_stack.len().saturating_sub(to_pop as usize);
        self.keyboard_mode_stack.truncate(new_len);

        // Reload active mode.
        let mode = self.keyboard_mode_stack.last().copied().unwrap_or(KeyboardModes::NO_MODE);
        self.set_keyboard_mode(mode.into(), KeyboardModesApplyBehavior::Replace);
    }

    #[inline]
    fn set_keyboard_mode(&mut self, mode: KeyboardModes, apply: KeyboardModesApplyBehavior) {
        if !self.config.kitty_keyboard {
            return;
        }

        self.set_keyboard_mode(mode.into(), apply);
    }

    #[inline]
    fn device_status(&mut self, arg: usize) {
        trace!("Reporting device status: {arg}");
        match arg {
            5 => {
                let text = String::from("\x1b[0n");
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            6 => {
                let pos = self.grid.cursor.point;
                let text = format!("\x1b[{};{}R", pos.line + 1, pos.column + 1);
                self.event_proxy.send_event(Event::PtyWrite(text));
            },
            _ => debug!("unknown device status query: {arg}"),
        };
    }

    #[inline]
    fn move_down_and_cr(&mut self, lines: usize) {
        trace!("Moving down and cr: {lines}");

        let lines = self.xterm_down_to_margin(lines);
        let line = self.grid.cursor.point.line + lines;
        self.goto(line.0, 0)
    }

    #[inline]
    fn move_up_and_cr(&mut self, lines: usize) {
        trace!("Moving up and cr: {lines}");

        let lines = self.xterm_up_to_margin(lines);
        let line = self.grid.cursor.point.line - lines;
        self.goto(line.0, 0)
    }

    /// Insert tab at cursor position.
    #[inline]
    fn put_tab(&mut self, mut count: u16) {
        // Kaava P16: xterm.js's `tab` does nothing past the last column (a wrap stays pending).
        if self.config.xterm_js && self.grid.cursor.input_needs_wrap {
            return;
        }
        // A tab after the last column is the same as a linebreak.
        if self.grid.cursor.input_needs_wrap {
            self.wrapline();
            return;
        }

        while self.grid.cursor.point.column < self.columns() && count != 0 {
            count -= 1;

            let c = self.grid.cursor.charsets[self.active_charset].map('\t');
            let cell = self.grid.cursor_cell();
            if cell.c == ' ' {
                cell.c = c;
            }

            loop {
                if (self.grid.cursor.point.column + 1) == self.columns() {
                    break;
                }

                self.grid.cursor.point.column += 1;

                if self.tabs[self.grid.cursor.point.column] {
                    break;
                }
            }
        }
    }

    /// Backspace.
    #[inline]
    fn backspace(&mut self) {
        trace!("Backspace");

        // Kaava P7: xterm.js's reverse wraparound. Past the last column with a wrap pending, the
        // cursor first goes back to it; at the first column, inside the scroll region, it goes
        // back over a soft wrap to the previous row's last cell (before a null cell left by a wide
        // char), and the row is no longer wrapped.
        if self.config.xterm_js && self.reverse_wrap {
            let cursor = self.grid.cursor.point;
            if self.grid.cursor.input_needs_wrap {
                self.grid.cursor.input_needs_wrap = false;
                return;
            }
            if cursor.column > 0 {
                self.grid.cursor.point.column -= 1;
                return;
            }
            let (top, bottom) = (self.scroll_region.start, self.scroll_region.end - 1);
            if cursor.line > top && cursor.line <= bottom && self.grid[cursor.line].wrapped() {
                self.grid[cursor.line].set_wrapped(false);
                let line: Line = cursor.line - 1;
                let mut column = self.grid.last_column();
                let cell = &self.grid[line][column];
                if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::ZERO_WIDTH | Flags::WRITTEN) {
                    column -= 1;
                }
                self.grid.cursor.point = Point::new(line, column);
            }
            return;
        }

        if self.grid.cursor.point.column > Column(0) {
            let line = self.grid.cursor.point.line.0 as usize;
            let column = self.grid.cursor.point.column.0;
            self.grid.cursor.point.column -= 1;
            self.grid.cursor.input_needs_wrap = false;
            self.damage.damage_line(line, column - 1, column);
        }
    }

    /// Carriage return.
    #[inline]
    fn carriage_return(&mut self) {
        trace!("Carriage return");
        let new_col = 0;
        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, new_col, self.grid.cursor.point.column.0);
        self.grid.cursor.point.column = Column(new_col);
        self.grid.cursor.input_needs_wrap = false;
    }

    /// Linefeed.
    #[inline]
    fn linefeed(&mut self) {
        trace!("Linefeed");
        // Kaava P23: from `x = cols + 1`, `x--` leaves it at `cols`, a wrap pending.
        let overflow = self.overflow();
        let next: Line = self.grid.cursor.point.line + 1;
        if next == self.scroll_region.end {
            // Kaava P13: xterm.js's link markers move with its lines.
            self.xterm_scroll_events();
            // Kaava P7: not `Handler::scroll_up`, which is `CSI S`.
            self.scroll_up_relative(self.scroll_region.start, 1);
        } else if next < self.screen_lines() {
            self.damage_cursor();
            self.grid.cursor.point.line += 1;
            self.damage_cursor();
            // Kaava P7: as xterm.js's `lineFeed`, an explicit line feed onto a row ends its wrap.
            self.grid[next].set_wrapped(false);
        }
        // Kaava P7: and it keeps the cursor in the row ("prevent this action from wrapping around
        // to the next line"): a pending wrap ends at the last column. With LNM (xterm.js's
        // `convertEol`), it also goes to the first column.
        if self.config.xterm_js {
            self.grid.cursor.input_needs_wrap = false;
            self.xoverflow = None;
            if self.mode.contains(TermMode::LINE_FEED_NEW_LINE) {
                self.grid.cursor.point.column = Column(0);
            } else if overflow {
                self.grid.cursor.input_needs_wrap = true;
            }
        }
    }

    /// Kaava P11: xterm.js's `index` (IND, and NEL's line feed): as its `lineFeed`, but the row
    /// moved onto keeps its wrap flag and LNM does not return the carriage.
    #[inline]
    fn index(&mut self) {
        if !self.config.xterm_js {
            return self.linefeed();
        }
        let next: Line = self.grid.cursor.point.line + 1;
        if next == self.scroll_region.end {
            self.xterm_scroll_events();
            self.scroll_up_relative(self.scroll_region.start, 1);
        } else if next < self.screen_lines() {
            self.damage_cursor();
            self.grid.cursor.point.line += 1;
            self.damage_cursor();
        }
        self.grid.cursor.input_needs_wrap = false;
    }

    /// Set current position as a tabstop.
    #[inline]
    fn bell(&mut self) {
        trace!("Bell");
        self.event_proxy.send_event(Event::Bell);
    }

    #[inline]
    fn substitute(&mut self) {
        trace!("[unimplemented] Substitute");
    }

    /// Run LF/NL.
    ///
    /// LF/NL mode has some interesting history. According to ECMA-48 4th
    /// edition, in LINE FEED mode,
    ///
    /// > The execution of the formatter functions LINE FEED (LF), FORM FEED
    /// > (FF), LINE TABULATION (VT) cause only movement of the active position in
    /// > the direction of the line progression.
    ///
    /// In NEW LINE mode,
    ///
    /// > The execution of the formatter functions LINE FEED (LF), FORM FEED
    /// > (FF), LINE TABULATION (VT) cause movement to the line home position on
    /// > the following line, the following form, etc. In the case of LF this is
    /// > referred to as the New Line (NL) option.
    ///
    /// Additionally, ECMA-48 4th edition says that this option is deprecated.
    /// ECMA-48 5th edition only mentions this option (without explanation)
    /// saying that it's been removed.
    ///
    /// As an emulator, we need to support it since applications may still rely
    /// on it.
    #[inline]
    fn newline(&mut self) {
        self.linefeed();

        if self.mode.contains(TermMode::LINE_FEED_NEW_LINE) {
            self.carriage_return();
        }
    }

    #[inline]
    fn set_horizontal_tabstop(&mut self) {
        trace!("Setting horizontal tabstop");
        self.tabs[self.grid.cursor.point.column] = true;
    }

    #[inline]
    fn scroll_up(&mut self, lines: usize) {
        let origin = self.scroll_region.start;
        if self.config.xterm_js {
            // Kaava P7: xterm.js's `scrollUp` removes the region's top lines; none go to the
            // history.
            let region = origin..self.scroll_region.end;
            // Kaava P13: per line, the top one deleted and a blank one inserted at the bottom.
            let (base, top, bottom) = (self.xbase(), origin.0 as i64, region.end.0 as i64 - 1);
            for _ in 0..lines.min((bottom - top + 1) as usize) {
                self.link_event(xterm_links::Event::Delete { index: base + top, amount: 1 });
                self.link_event(xterm_links::Event::Insert { index: base + bottom, amount: 1 });
            }
            self.grid.scroll_up_in_place(&region, lines);
            self.mark_fully_damaged();
            return;
        }
        self.scroll_up_relative(origin, lines);
    }

    #[inline]
    fn scroll_down(&mut self, lines: usize) {
        let origin = self.scroll_region.start;
        if self.config.xterm_js {
            // Kaava P11: xterm.js's `scrollDown` (SD) inserts its blank lines with the default
            // attributes, not the erase background.
            let bg = mem::replace(&mut self.grid.cursor.template.bg, Color::Named(NamedColor::Background));
            // Kaava P13: per line, the bottom one deleted and a blank one inserted at the top.
            let (base, top, bottom) = (self.xbase(), origin.0 as i64, self.scroll_region.end.0 as i64 - 1);
            for _ in 0..lines.min((bottom - top + 1) as usize) {
                self.link_event(xterm_links::Event::Delete { index: base + bottom, amount: 1 });
                self.link_event(xterm_links::Event::Insert { index: base + top, amount: 1 });
            }
            self.scroll_down_relative(origin, lines);
            self.grid.cursor.template.bg = bg;
            return;
        }
        self.scroll_down_relative(origin, lines);
    }

    #[inline]
    fn insert_blank_lines(&mut self, lines: usize) {
        trace!("Inserting blank {lines} lines");
        // Kaava P16: xterm.js's `insertLines` clamps the cursor first (a pending wrap ends), also
        // when the cursor is outside the region and nothing else happens.
        if self.config.xterm_js {
            self.grid.cursor.input_needs_wrap = false;
        }

        let origin = self.grid.cursor.point.line;
        if self.scroll_region.contains(&origin) {
            // Kaava P13: per line, the region's bottom one deleted and a blank one inserted here.
            let (base, y, bottom) = (self.xbase(), origin.0 as i64, self.scroll_region.end.0 as i64 - 1);
            for _ in 0..lines.min((bottom - y + 1) as usize) {
                self.link_event(xterm_links::Event::Delete { index: base + bottom, amount: 1 });
                self.link_event(xterm_links::Event::Insert { index: base + y, amount: 1 });
            }
            self.scroll_down_relative(origin, lines);
            // Kaava P7: xterm.js's `insertLines` homes the column.
            if self.config.xterm_js {
                self.grid.cursor.point.column = Column(0);
                self.grid.cursor.input_needs_wrap = false;
            }
        }
    }

    #[inline]
    fn delete_lines(&mut self, lines: usize) {
        // Kaava P16: as `insert_blank_lines`.
        if self.config.xterm_js {
            self.grid.cursor.input_needs_wrap = false;
        }
        let origin = self.grid.cursor.point.line;
        let lines = cmp::min(self.screen_lines() - origin.0 as usize, lines);

        trace!("Deleting {lines} lines");

        if lines > 0 && self.scroll_region.contains(&origin) {
            if self.config.xterm_js {
                // Kaava P7: xterm.js's `deleteLines` drops the lines (none go to the history, even
                // from the top row) and homes the column.
                let region = origin..self.scroll_region.end;
                // Kaava P13: per line, this one deleted and a blank one inserted at the bottom.
                let (base, y, bottom) = (self.xbase(), origin.0 as i64, region.end.0 as i64 - 1);
                for _ in 0..lines.min((bottom - y + 1) as usize) {
                    self.link_event(xterm_links::Event::Delete { index: base + y, amount: 1 });
                    self.link_event(xterm_links::Event::Insert { index: base + bottom, amount: 1 });
                }
                self.grid.scroll_up_in_place(&region, lines);
                self.grid.cursor.point.column = Column(0);
                self.grid.cursor.input_needs_wrap = false;
                self.mark_fully_damaged();
            } else {
                self.scroll_up_relative(origin, lines);
            }
        }
    }

    #[inline]
    fn erase_chars(&mut self, count: usize) {
        let cursor = &self.grid.cursor;

        trace!("Erasing chars: count={}, col={}", count, cursor.point.column);

        let start = cursor.point.column;
        let end = cmp::min(start + count, Column(self.columns()));

        // Cleared cells have current background color set (`xterm_erase`).
        let line = cursor.point.line;
        self.damage.damage_line(line.0 as usize, start.0, end.0);
        self.xterm_erase(line, start.0, end.0);
        // Kaava P7: xterm.js's `eraseChars` clamps the cursor first, which ends a pending wrap.
        if self.config.xterm_js {
            self.grid.cursor.input_needs_wrap = false;
        }
    }

    #[inline]
    fn delete_chars(&mut self, count: usize) {
        if self.config.xterm_js {
            return self.xterm_shift_cells(count, false);
        }
        let columns = self.columns();
        let cursor = &self.grid.cursor;
        let bg = cursor.template.bg;

        // Ensure deleting within terminal bounds.
        let count = cmp::min(count, columns);

        let start = cursor.point.column.0;
        let end = cmp::min(start + count, columns - 1);
        let num_cells = columns - end;

        let line = cursor.point.line;
        self.damage.damage_line(line.0 as usize, 0, self.columns() - 1);
        let row = &mut self.grid[line][..];

        for offset in 0..num_cells {
            row.swap(start + offset, end + offset);
        }

        // Clear last `count` cells in the row. If deleting 1 char, need to delete
        // 1 cell.
        let end = columns - count;
        for cell in &mut row[end..] {
            *cell = bg.into();
        }
    }

    #[inline]
    fn move_backward_tabs(&mut self, count: u16) {
        trace!("Moving backward {count} tabs");

        let old_col = self.grid.cursor.point.column.0;
        for _ in 0..count {
            let mut col = self.grid.cursor.point.column;

            if col == 0 {
                break;
            }

            for i in (0..(col.0)).rev() {
                if self.tabs[index::Column(i)] {
                    col = index::Column(i);
                    break;
                }
            }
            self.grid.cursor.point.column = col;
        }

        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, self.grid.cursor.point.column.0, old_col);
    }

    #[inline]
    fn move_forward_tabs(&mut self, count: u16) {
        trace!("Moving forward {count} tabs");

        let num_cols = self.columns();
        let old_col = self.grid.cursor.point.column.0;
        for _ in 0..count {
            let mut col = self.grid.cursor.point.column;

            if col == num_cols - 1 {
                break;
            }

            for i in col.0 + 1..num_cols {
                col = index::Column(i);
                if self.tabs[col] {
                    break;
                }
            }

            self.grid.cursor.point.column = col;
        }

        let line = self.grid.cursor.point.line.0 as usize;
        self.damage.damage_line(line, old_col, self.grid.cursor.point.column.0);
    }

    #[inline]
    fn save_cursor_position(&mut self) {
        trace!("Saving cursor position");

        self.grid.saved_cursor = self.grid.cursor.clone();
        // Kaava P11: xterm.js's `saveCursor` saves the mapping in use, not the designations.
        let buffer = self.buffer_index();
        self.saved_charset[buffer] = self.charset;
        // Kaava P23: `savedX = x`, `cols + 1` too.
        self.saved_overflow[buffer] = self.overflow();
        if self.config.xterm_js {
            self.save_xterm_pen();
        }
    }

    #[inline]
    fn restore_cursor_position(&mut self) {
        trace!("Restoring cursor position");

        self.damage_cursor();
        self.grid.cursor = self.grid.saved_cursor.clone();
        if self.config.xterm_js {
            // Kaava P11: only the mapping in use is restored (the saved cursor's designations are
            // the global ones, `set_charsets`).
            self.charset = self.saved_charset[self.buffer_index()];
            // Kaava P15: `fg` and `bg` come back; the `extended` in use stays.
            (self.xpen.underline, self.xpen.has_extended) = self.saved_pen[self.buffer_index()];
            self.apply_xterm_pen();
            // Kaava P7: xterm.js's `restoreCursor` clamps the position (`_restrictCursor`), which
            // also ends a pending wrap.
            let (top, bottom) = if self.mode.contains(TermMode::ORIGIN) {
                (self.scroll_region.start, self.scroll_region.end - 1)
            } else {
                (Line(0), self.bottommost_line())
            };
            let last = self.grid.last_column();
            let saved_overflow = self.saved_overflow[self.buffer_index()];
            let cursor = &mut self.grid.cursor;
            cursor.point.line = cmp::max(cmp::min(cursor.point.line, bottom), top);
            // `x = savedX`: past the last column with a wrap pending when saved; Kaava P26: one
            // further with P23's `cols + 1`, which counts once an alternate buffer not shown has
            // been widened (it keeps `savedX` across the resize).
            let overflow = cursor.input_needs_wrap && saved_overflow;
            let x = cursor.point.column + usize::from(cursor.input_needs_wrap) + usize::from(overflow);
            cursor.point.column = cmp::min(x, last);
            cursor.input_needs_wrap = false;
        }
        self.damage_cursor();
    }

    #[inline]
    fn clear_line(&mut self, mode: ansi::LineClearMode) {
        trace!("Clearing line: {mode:?}");
        // Kaava P23: `_restrictCursor(cols)`: `x` is at most `cols`.
        self.xoverflow = None;

        let cursor = &self.grid.cursor;
        let point = cursor.point;

        let (left, right) = match mode {
            ansi::LineClearMode::Right if cursor.input_needs_wrap => return,
            ansi::LineClearMode::Right => (point.column, Column(self.columns())),
            // Kaava P7: with a wrap pending, xterm.js's `x` is past the last column and erases one
            // cell more (seen only in an alternate screen row longer than the screen).
            ansi::LineClearMode::Left if self.config.xterm_js && cursor.input_needs_wrap => {
                (Column(0), cmp::min(point.column + 2, Column(self.grid[point.line].len())))
            },
            ansi::LineClearMode::Left => (Column(0), point.column + 1),
            ansi::LineClearMode::All => (Column(0), Column(self.columns())),
        };

        self.damage.damage_line(point.line.0 as usize, left.0, right.0 - 1);

        self.xterm_erase(point.line, left.0, right.0);
        // Kaava P7: xterm.js's `eraseInLine` ends the row's wrap for `EL 2`, and for `EL 0` from
        // the first column.
        if left == 0 && !matches!(mode, ansi::LineClearMode::Left) {
            self.grid[point.line].set_wrapped(false);
        }

        let range = self.grid.cursor.point.line..=self.grid.cursor.point.line;
        self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
    }

    /// Set the indexed color value.
    #[inline]
    fn set_color(&mut self, index: usize, color: Rgb) {
        trace!("Setting color[{index}] = {color:?}");

        // Damage terminal if the color changed and it's not the cursor.
        if index != NamedColor::Cursor as usize && self.colors[index] != Some(color) {
            self.mark_fully_damaged();
        }

        self.colors[index] = Some(color);
    }

    /// Respond to a color query escape sequence.
    #[inline]
    fn dynamic_color_sequence(&mut self, prefix: String, index: usize, terminator: &str) {
        trace!("Requested write of escape sequence for color code {prefix}: color[{index}]");

        let terminator = terminator.to_owned();
        self.event_proxy.send_event(Event::ColorRequest(
            index,
            Arc::new(move |color| {
                format!(
                    "\x1b]{};rgb:{1:02x}{1:02x}/{2:02x}{2:02x}/{3:02x}{3:02x}{4}",
                    prefix, color.r, color.g, color.b, terminator
                )
            }),
        ));
    }

    /// Reset the indexed color to original value.
    #[inline]
    fn reset_color(&mut self, index: usize) {
        trace!("Resetting color[{index}]");

        // Damage terminal if the color changed and it's not the cursor.
        if index != NamedColor::Cursor as usize && self.colors[index].is_some() {
            self.mark_fully_damaged();
        }

        self.colors[index] = None;
    }

    /// Store data into clipboard.
    #[inline]
    fn clipboard_store(&mut self, clipboard: u8, base64: &[u8]) {
        if !matches!(self.config.osc52, Osc52::OnlyCopy | Osc52::CopyPaste) {
            debug!("Denied osc52 store");
            return;
        }

        let clipboard_type = match clipboard {
            b'c' => ClipboardType::Clipboard,
            b'p' | b's' => ClipboardType::Selection,
            _ => return,
        };

        if let Ok(bytes) = Base64.decode(base64) {
            if let Ok(text) = String::from_utf8(bytes) {
                self.event_proxy.send_event(Event::ClipboardStore(clipboard_type, text));
            }
        }
    }

    /// Load data from clipboard.
    #[inline]
    fn clipboard_load(&mut self, clipboard: u8, terminator: &str) {
        if !matches!(self.config.osc52, Osc52::OnlyPaste | Osc52::CopyPaste) {
            debug!("Denied osc52 load");
            return;
        }

        let clipboard_type = match clipboard {
            b'c' => ClipboardType::Clipboard,
            b'p' | b's' => ClipboardType::Selection,
            _ => return,
        };

        let terminator = terminator.to_owned();

        self.event_proxy.send_event(Event::ClipboardLoad(
            clipboard_type,
            Arc::new(move |text| {
                let base64 = Base64.encode(text);
                format!("\x1b]52;{};{}{}", clipboard as char, base64, terminator)
            }),
        ));
    }

    #[inline]
    fn clear_screen(&mut self, mode: ansi::ClearMode) {
        trace!("Clearing screen: {mode:?}");
        // Kaava P23: `_restrictCursor(cols)`: `x` is at most `cols`.
        self.xoverflow = None;

        let screen_lines = self.screen_lines();

        // Kaava P13: xterm.js's `_resetBufferLine` clears the markers of every line it resets
        // (all but the cursor's, for ED 0 and 1); ED 3 trims the lines above the screen.
        if self.config.xterm_js && !self.links.is_empty() {
            let (base, y) = (self.xbase(), self.grid.cursor.point.line.0 as i64);
            let reset = match mode {
                ansi::ClearMode::Above => 0..y,
                ansi::ClearMode::Below => y + 1..screen_lines as i64,
                ansi::ClearMode::All => 0..screen_lines as i64,
                ansi::ClearMode::Saved => 0..0,
            };
            for j in reset {
                self.link_event(xterm_links::Event::Clear(base + j));
            }
            if matches!(mode, ansi::ClearMode::Saved) && base > 0 {
                self.link_event(xterm_links::Event::Trim(base));
            }
        }
        if self.config.xterm_js && matches!(mode, ansi::ClearMode::Saved) && !self.mode.contains(TermMode::ALT_SCREEN) {
            self.xbase_main = 0;
            // Kaava P20: the embedder's history beyond this `Term` goes too.
            self.scrollback_clears += 1;
        }

        match mode {
            ansi::ClearMode::Above => {
                let cursor = self.grid.cursor.point;

                // If clearing more than one line.
                // Kaava P7: xterm.js clears the first line from the second one too.
                if cursor.line > 1 || (self.config.xterm_js && cursor.line == 1) {
                    // Fully clear all lines before the current line.
                    self.xterm_reset_rows(0, cursor.line.0);
                }

                // Clear up to the current column in the current line.
                // Kaava P7: one cell more with a wrap pending, as `EL 1`.
                let past = usize::from(self.config.xterm_js && self.grid.cursor.input_needs_wrap);
                let width = if past == 1 { self.grid[cursor.line].len() } else { self.columns() };
                let end = cmp::min(cursor.column + 1 + past, Column(width));
                self.xterm_erase(cursor.line, 0, end.0);
                // Kaava P7: as xterm.js's `eraseInDisplay`: the line's wrap ends, and when the
                // whole line went, the wrap of the line after it ends too. xterm.js finds that line
                // by its screen row used as a buffer index (`lines.get(j + 1)`), so it is a line in
                // the history unless the history is empty (and with nothing there, it throws).
                self.grid[cursor.line].set_wrapped(false);
                if end >= self.columns() {
                    let line: Line = cursor.line + 1 - self.grid.history_size() as i32;
                    if line < self.screen_lines() as i32 {
                        self.grid[line].set_wrapped(false);
                    }
                }

                let range = Line(0)..=cursor.line;
                self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
            },
            ansi::ClearMode::Below => {
                let cursor = self.grid.cursor.point;
                // Kaava P7: with a wrap pending, xterm.js's cursor is past the last column, and its
                // line keeps every cell.
                if !(self.config.xterm_js && self.grid.cursor.input_needs_wrap) {
                    self.xterm_erase(cursor.line, cursor.column.0, self.columns());
                    // Kaava P7: xterm.js's `eraseInDisplay` ends the line's wrap from column 0.
                    if cursor.column == 0 {
                        self.grid[cursor.line].set_wrapped(false);
                    }
                }

                if (cursor.line.0 as usize) < screen_lines - 1 {
                    self.xterm_reset_rows(cursor.line.0 + 1, screen_lines as i32);
                }

                let range = cursor.line..Line(screen_lines as i32);
                self.selection = self.selection.take().filter(|s| !s.intersects_range(range));
            },
            ansi::ClearMode::All => {
                // Kaava P7: xterm.js clears the main screen in place too: nothing goes to the
                // history (`scrollOnEraseInDisplay` is off).
                if self.mode.contains(TermMode::ALT_SCREEN) || self.config.xterm_js {
                    self.xterm_reset_rows(0, screen_lines as i32);
                } else {
                    let old_offset = self.grid.display_offset();

                    self.grid.clear_viewport();

                    // Compute number of lines scrolled by clearing the viewport.
                    let lines = self.grid.display_offset().saturating_sub(old_offset);

                    self.vi_mode_cursor.point.line =
                        (self.vi_mode_cursor.point.line - lines).grid_clamp(self, Boundary::Grid);
                }

                self.selection = None;
            },
            ansi::ClearMode::Saved if self.history_size() > 0 || (self.config.xterm_js && self.rows_above > 0 && !self.mode.contains(TermMode::ALT_SCREEN)) => {
                // Kaava P7: xterm.js's saved line is absolute and stays where it was while the
                // lines above the screen go: relative to the screen, it moves down by as many.
                // Kaava P20: all of xterm.js's scrollback goes, the rows above this `Term`'s own
                // history too (`trimStart(lines.length - rows)`; its `ybase` is at most its
                // `scrollback`).
                if self.config.xterm_js {
                    let above = if self.mode.contains(TermMode::ALT_SCREEN) { 0 } else { mem::take(&mut self.rows_above) };
                    let ybase = cmp::min(self.grid.history_size() + above, cmp::max(self.xterm_scrollback, self.grid.history_size()));
                    self.grid.saved_cursor.point.line += ybase as i32;
                }
                self.grid.clear_history();

                self.vi_mode_cursor.point.line =
                    self.vi_mode_cursor.point.line.grid_clamp(self, Boundary::Cursor);

                self.selection = self.selection.take().filter(|s| !s.intersects_range(..Line(0)));
            },
            // We have no history to clear.
            ansi::ClearMode::Saved => (),
        }

        self.mark_fully_damaged();
    }

    #[inline]
    fn clear_tabs(&mut self, mode: ansi::TabulationClearMode) {
        trace!("Clearing tabs: {mode:?}");
        match mode {
            ansi::TabulationClearMode::Current => {
                self.tabs[self.grid.cursor.point.column] = false;
            },
            ansi::TabulationClearMode::All => {
                self.tabs.clear_all();
            },
        }
    }

    /// Reset all important fields in the term struct.
    #[inline]
    fn reset_state(&mut self) {
        if self.mode.contains(TermMode::ALT_SCREEN) {
            mem::swap(&mut self.grid, &mut self.inactive_grid);
        }
        self.active_charset = Default::default();
        self.charset = StandardCharset::Ascii;
        self.saved_charset = [StandardCharset::Ascii; 2];
        // Kaava P13: xterm.js's reset makes new buffers; the old ones' markers stay as they are.
        self.links.orphan();
        self.xbase_main = 0;
        // Kaava P20: new buffers, so no scrollback beyond this `Term` either.
        self.scrollback_clears += 1;
        self.rows_above = 0;
        // Kaava P15: a new pen and new buffers.
        self.xpen = XtermPen::default();
        self.saved_pen = [(false, false); 2];
        // Kaava P23: new buffers.
        self.xoverflow = None;
        self.saved_overflow = [false; 2];
        // Kaava P14: xterm.js's reset (`CoreTerminal.reset`) keeps what is not one of the services
        // it resets: a hidden cursor (`CoreService.isCursorHidden`), LNM (the `convertEol` option)
        // and the title and its stack (the client's, and `InputHandler`'s).
        let kept = if self.config.xterm_js {
            Some((self.mode & (TermMode::SHOW_CURSOR | TermMode::LINE_FEED_NEW_LINE), self.title.take(), mem::take(&mut self.title_stack)))
        } else {
            None
        };
        self.cursor_style = None;
        self.grid.reset();
        self.inactive_grid.reset();
        self.scroll_region = Line(0)..Line(self.screen_lines() as i32);
        // Kaava P7: xterm.js's reset makes new buffers.
        self.reverse_wrap = false;
        if self.config.xterm_js {
            self.inactive_grid.update_history(0);
            self.alt_max_length = self.screen_lines();
        }
        self.tabs = TabStops::new(self.columns());
        self.inactive_tabs = TabStops::new(self.columns());
        self.title_stack = Vec::new();
        self.title = None;
        self.selection = None;
        self.vi_mode_cursor = Default::default();
        self.keyboard_mode_stack = Default::default();
        self.inactive_keyboard_mode_stack = Default::default();

        // Preserve vi mode across resets.
        self.mode &= TermMode::VI;
        self.mode.insert(TermMode::default());
        if let Some((mode, title, title_stack)) = kept {
            self.mode.remove(TermMode::SHOW_CURSOR | TermMode::LINE_FEED_NEW_LINE);
            self.mode.insert(mode);
            self.title = title;
            self.title_stack = title_stack;
        }

        self.event_proxy.send_event(Event::CursorBlinkingChange);
        self.mark_fully_damaged();
    }

    #[inline]
    fn reverse_index(&mut self) {
        trace!("Reversing index");
        // Kaava P7: xterm.js's `reverseIndex` clamps the cursor first, which ends a pending wrap.
        if self.config.xterm_js {
            self.grid.cursor.input_needs_wrap = false;
        }
        // If cursor is at the top.
        if self.grid.cursor.point.line == self.scroll_region.start {
            // Kaava P11: not `Handler::scroll_down` (SD), whose blank line differs in xterm.js.
            let origin = self.scroll_region.start;
            self.scroll_down_relative(origin, 1);
        } else {
            self.damage_cursor();
            self.grid.cursor.point.line = cmp::max(self.grid.cursor.point.line - 1, Line(0));
            self.damage_cursor();
        }
    }

    #[inline]
    fn set_hyperlink(&mut self, hyperlink: Option<Hyperlink>) {
        trace!("Setting hyperlink: {hyperlink:?}");
        if self.config.xterm_js {
            // Kaava P13: xterm.js's `_createHyperlink` registers the link at the cursor's line
            // (`id=` with nothing after it is no id).
            let link = hyperlink.map(|link| {
                let id = link.id.filter(|id| !id.is_empty());
                let (buffer, line) = (self.link_buffer(), self.xbase() + self.grid.cursor.point.line.0 as i64);
                let url_id = self.links.register(id.as_deref(), &link.uri, buffer, line);
                cell::Hyperlink::with_url_id(id, link.uri, url_id)
            });
            // Kaava P15: into `extended`, then `updateExtended`.
            self.xpen.link = link;
            self.xpen.update_extended();
            self.apply_xterm_pen();
            return;
        }
        self.grid.cursor.template.set_hyperlink(hyperlink.map(|e| e.into()));
    }

    /// Set a terminal attribute.
    #[inline]
    fn terminal_attribute(&mut self, attr: Attr) {
        trace!("Setting attribute: {attr:?}");
        if self.config.xterm_js && self.xterm_attribute(&attr) {
            return;
        }
        let cursor = &mut self.grid.cursor;
        match attr {
            Attr::Foreground(color) => cursor.template.fg = color,
            Attr::Background(color) => cursor.template.bg = color,
            Attr::UnderlineColor(color) => cursor.template.set_underline_color(color),
            Attr::Reset => {
                cursor.template.fg = Color::Named(NamedColor::Foreground);
                cursor.template.bg = Color::Named(NamedColor::Background);
                cursor.template.flags = Flags::empty();
                cursor.template.set_underline_color(None);
            },
            Attr::Reverse => cursor.template.flags.insert(Flags::INVERSE),
            Attr::CancelReverse => cursor.template.flags.remove(Flags::INVERSE),
            Attr::Bold => cursor.template.flags.insert(Flags::BOLD),
            Attr::CancelBold => cursor.template.flags.remove(Flags::BOLD),
            Attr::Dim => cursor.template.flags.insert(Flags::DIM),
            Attr::CancelBoldDim => cursor.template.flags.remove(Flags::BOLD | Flags::DIM),
            Attr::Italic => cursor.template.flags.insert(Flags::ITALIC),
            Attr::CancelItalic => cursor.template.flags.remove(Flags::ITALIC),
            Attr::Underline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::UNDERLINE);
            },
            Attr::DoubleUnderline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::DOUBLE_UNDERLINE);
            },
            Attr::Undercurl => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::UNDERCURL);
            },
            Attr::DottedUnderline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::DOTTED_UNDERLINE);
            },
            Attr::DashedUnderline => {
                cursor.template.flags.remove(Flags::ALL_UNDERLINES);
                cursor.template.flags.insert(Flags::DASHED_UNDERLINE);
            },
            Attr::CancelUnderline => cursor.template.flags.remove(Flags::ALL_UNDERLINES),
            Attr::Hidden => cursor.template.flags.insert(Flags::HIDDEN),
            Attr::CancelHidden => cursor.template.flags.remove(Flags::HIDDEN),
            Attr::Strike => cursor.template.flags.insert(Flags::STRIKEOUT),
            Attr::CancelStrike => cursor.template.flags.remove(Flags::STRIKEOUT),
            // Kaava P6, as xterm.js: SGR 5 blinks (SGR 6, rapid blink, is ignored there too).
            Attr::BlinkSlow => cursor.template.flags.insert(Flags::BLINK),
            Attr::CancelBlink => cursor.template.flags.remove(Flags::BLINK),
            Attr::Overline => cursor.template.flags.insert(Flags::OVERLINE),
            Attr::CancelOverline => cursor.template.flags.remove(Flags::OVERLINE),
            _ => {
                debug!("Term got unhandled attr: {attr:?}");
            },
        }
    }

    #[inline]
    fn set_private_mode(&mut self, mode: PrivateMode) {
        if self.config.xterm_js && self.xterm_private_mode(mode, true) {
            return;
        }
        let mode = match mode {
            PrivateMode::Named(mode) => mode,
            PrivateMode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in set_private_mode");
                return;
            },
        };

        trace!("Setting private mode: {mode:?}");
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.insert(TermMode::URGENCY_HINTS),
            NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if !self.mode.contains(TermMode::ALT_SCREEN) {
                    self.swap_alt();
                } else if self.config.xterm_js {
                    // Kaava P7: xterm.js saves the cursor for every `?1049h`, here into the
                    // alternate screen's saved cursor.
                    self.save_cursor_position();
                }
            },
            NamedPrivateMode::ShowCursor => self.mode.insert(TermMode::SHOW_CURSOR),
            NamedPrivateMode::CursorKeys => self.mode.insert(TermMode::APP_CURSOR),
            // Mouse protocols are mutually exclusive.
            NamedPrivateMode::ReportMouseClicks => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_REPORT_CLICK);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportCellMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_DRAG);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportAllMouseMotion => {
                self.mode.remove(TermMode::MOUSE_MODE);
                self.mode.insert(TermMode::MOUSE_MOTION);
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportFocusInOut => self.mode.insert(TermMode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.insert(TermMode::BRACKETED_PASTE),
            // Mouse encodings are mutually exclusive.
            NamedPrivateMode::SgrMouse => {
                self.mode.remove(TermMode::UTF8_MOUSE);
                self.mode.insert(TermMode::SGR_MOUSE);
            },
            NamedPrivateMode::Utf8Mouse => {
                self.mode.remove(TermMode::SGR_MOUSE);
                self.mode.insert(TermMode::UTF8_MOUSE);
            },
            NamedPrivateMode::AlternateScroll => self.mode.insert(TermMode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.insert(TermMode::LINE_WRAP),
            NamedPrivateMode::Origin => {
                self.mode.insert(TermMode::ORIGIN);
                self.goto(0, 0);
            },
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                style.blinking = true;
                self.event_proxy.send_event(Event::CursorBlinkingChange);
            },
            NamedPrivateMode::SyncUpdate => (),
        }
    }

    #[inline]
    fn unset_private_mode(&mut self, mode: PrivateMode) {
        if self.config.xterm_js && self.xterm_private_mode(mode, false) {
            return;
        }
        let mode = match mode {
            PrivateMode::Named(mode) => mode,
            PrivateMode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in unset_private_mode");
                return;
            },
        };

        trace!("Unsetting private mode: {mode:?}");
        match mode {
            NamedPrivateMode::UrgencyHints => self.mode.remove(TermMode::URGENCY_HINTS),
            NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                if self.mode.contains(TermMode::ALT_SCREEN) {
                    self.swap_alt();
                    // Kaava P7: xterm.js restores the cursor saved on entering, which a resize may
                    // have moved (and which the main screen's cursor is not).
                    if self.config.xterm_js {
                        self.restore_cursor_position();
                    }
                } else if self.config.xterm_js {
                    // Kaava P7: and it restores it for every `?1049l`.
                    self.restore_cursor_position();
                }
            },
            NamedPrivateMode::ShowCursor => self.mode.remove(TermMode::SHOW_CURSOR),
            NamedPrivateMode::CursorKeys => self.mode.remove(TermMode::APP_CURSOR),
            NamedPrivateMode::ReportMouseClicks => {
                // Kaava P11: xterm.js has one tracking protocol; resetting any of them ends it.
                self.mode.remove(if self.config.xterm_js { TermMode::MOUSE_MODE } else { TermMode::MOUSE_REPORT_CLICK });
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportCellMouseMotion => {
                // Kaava P11: xterm.js has one tracking protocol; resetting any of them ends it.
                self.mode.remove(if self.config.xterm_js { TermMode::MOUSE_MODE } else { TermMode::MOUSE_DRAG });
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportAllMouseMotion => {
                // Kaava P11: xterm.js has one tracking protocol; resetting any of them ends it.
                self.mode.remove(if self.config.xterm_js { TermMode::MOUSE_MODE } else { TermMode::MOUSE_MOTION });
                self.event_proxy.send_event(Event::MouseCursorDirty);
            },
            NamedPrivateMode::ReportFocusInOut => self.mode.remove(TermMode::FOCUS_IN_OUT),
            NamedPrivateMode::BracketedPaste => self.mode.remove(TermMode::BRACKETED_PASTE),
            NamedPrivateMode::SgrMouse => self.mode.remove(TermMode::SGR_MOUSE),
            NamedPrivateMode::Utf8Mouse => self.mode.remove(TermMode::UTF8_MOUSE),
            NamedPrivateMode::AlternateScroll => self.mode.remove(TermMode::ALTERNATE_SCROLL),
            NamedPrivateMode::LineWrap => self.mode.remove(TermMode::LINE_WRAP),
            NamedPrivateMode::Origin => self.mode.remove(TermMode::ORIGIN),
            NamedPrivateMode::ColumnMode => self.deccolm(),
            NamedPrivateMode::BlinkingCursor => {
                let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                style.blinking = false;
                self.event_proxy.send_event(Event::CursorBlinkingChange);
            },
            NamedPrivateMode::SyncUpdate => (),
        }
    }

    #[inline]
    fn report_private_mode(&mut self, mode: PrivateMode) {
        trace!("Reporting private mode {mode:?}");
        let state = match mode {
            PrivateMode::Named(mode) => match mode {
                NamedPrivateMode::CursorKeys => self.mode.contains(TermMode::APP_CURSOR).into(),
                NamedPrivateMode::Origin => self.mode.contains(TermMode::ORIGIN).into(),
                NamedPrivateMode::LineWrap => self.mode.contains(TermMode::LINE_WRAP).into(),
                NamedPrivateMode::BlinkingCursor => {
                    let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
                    style.blinking.into()
                },
                NamedPrivateMode::ShowCursor => self.mode.contains(TermMode::SHOW_CURSOR).into(),
                NamedPrivateMode::ReportMouseClicks => {
                    self.mode.contains(TermMode::MOUSE_REPORT_CLICK).into()
                },
                NamedPrivateMode::ReportCellMouseMotion => {
                    self.mode.contains(TermMode::MOUSE_DRAG).into()
                },
                NamedPrivateMode::ReportAllMouseMotion => {
                    self.mode.contains(TermMode::MOUSE_MOTION).into()
                },
                NamedPrivateMode::ReportFocusInOut => {
                    self.mode.contains(TermMode::FOCUS_IN_OUT).into()
                },
                NamedPrivateMode::Utf8Mouse => self.mode.contains(TermMode::UTF8_MOUSE).into(),
                NamedPrivateMode::SgrMouse => self.mode.contains(TermMode::SGR_MOUSE).into(),
                NamedPrivateMode::AlternateScroll => {
                    self.mode.contains(TermMode::ALTERNATE_SCROLL).into()
                },
                NamedPrivateMode::UrgencyHints => {
                    self.mode.contains(TermMode::URGENCY_HINTS).into()
                },
                NamedPrivateMode::SwapScreenAndSetRestoreCursor => {
                    self.mode.contains(TermMode::ALT_SCREEN).into()
                },
                NamedPrivateMode::BracketedPaste => {
                    self.mode.contains(TermMode::BRACKETED_PASTE).into()
                },
                NamedPrivateMode::SyncUpdate => ModeState::Reset,
                NamedPrivateMode::ColumnMode => ModeState::NotSupported,
            },
            PrivateMode::Unknown(_) => ModeState::NotSupported,
        };

        self.event_proxy.send_event(Event::PtyWrite(format!(
            "\x1b[?{};{}$y",
            mode.raw(),
            state as u8,
        )));
    }

    #[inline]
    fn set_mode(&mut self, mode: ansi::Mode) {
        let mode = match mode {
            ansi::Mode::Named(mode) => mode,
            ansi::Mode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in set_mode");
                return;
            },
        };

        trace!("Setting public mode: {mode:?}");
        match mode {
            NamedMode::Insert => self.mode.insert(TermMode::INSERT),
            NamedMode::LineFeedNewLine => self.mode.insert(TermMode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn unset_mode(&mut self, mode: ansi::Mode) {
        let mode = match mode {
            ansi::Mode::Named(mode) => mode,
            ansi::Mode::Unknown(mode) => {
                debug!("Ignoring unknown mode {mode} in unset_mode");
                return;
            },
        };

        trace!("Setting public mode: {mode:?}");
        match mode {
            NamedMode::Insert => {
                self.mode.remove(TermMode::INSERT);
                self.mark_fully_damaged();
            },
            NamedMode::LineFeedNewLine => self.mode.remove(TermMode::LINE_FEED_NEW_LINE),
        }
    }

    #[inline]
    fn report_mode(&mut self, mode: ansi::Mode) {
        trace!("Reporting mode {mode:?}");
        let state = match mode {
            ansi::Mode::Named(mode) => match mode {
                NamedMode::Insert => self.mode.contains(TermMode::INSERT).into(),
                NamedMode::LineFeedNewLine => {
                    self.mode.contains(TermMode::LINE_FEED_NEW_LINE).into()
                },
            },
            ansi::Mode::Unknown(_) => ModeState::NotSupported,
        };

        self.event_proxy.send_event(Event::PtyWrite(format!(
            "\x1b[{};{}$y",
            mode.raw(),
            state as u8,
        )));
    }

    #[inline]
    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        // Fallback to the last line as default.
        let mut bottom = bottom.unwrap_or_else(|| self.screen_lines());
        // Kaava P7: as xterm.js's `setScrollRegion`, a bottom past the screen (or 0) is its last
        // line, and only then is an empty or inverted region ignored.
        if self.config.xterm_js && (bottom == 0 || bottom > self.screen_lines()) {
            bottom = self.screen_lines();
        }

        if top >= bottom {
            debug!("Invalid scrolling region: ({top};{bottom})");
            return;
        }

        // Bottom should be included in the range, but range end is not
        // usually included. One option would be to use an inclusive
        // range, but instead we just let the open range end be 1
        // higher.
        let start = Line(top as i32 - 1);
        let end = Line(bottom as i32);

        trace!("Setting scrolling region: ({start};{end})");

        let screen_lines = Line(self.screen_lines() as i32);
        self.scroll_region.start = cmp::min(start, screen_lines);
        self.scroll_region.end = cmp::min(end, screen_lines);
        self.goto(0, 0);
    }

    #[inline]
    fn set_keypad_application_mode(&mut self) {
        trace!("Setting keypad application mode");
        self.mode.insert(TermMode::APP_KEYPAD);
    }

    #[inline]
    fn unset_keypad_application_mode(&mut self) {
        trace!("Unsetting keypad application mode");
        self.mode.remove(TermMode::APP_KEYPAD);
    }

    #[inline]
    fn configure_charset(&mut self, index: CharsetIndex, charset: StandardCharset) {
        trace!("Configuring charset {index:?} as {charset:?}");
        if self.config.xterm_js {
            // Kaava P11: xterm.js's `setgCharset`: one global set, and the mapping in use follows
            // a designation of the active level.
            let mut sets = self.grid.cursor.charsets.clone();
            sets[index] = charset;
            self.set_charsets(sets);
            if self.active_charset == index {
                self.charset = charset;
            }
            return;
        }
        self.grid.cursor.charsets[index] = charset;
    }

    #[inline]
    fn set_active_charset(&mut self, index: CharsetIndex) {
        trace!("Setting active charset {index:?}");
        self.active_charset = index;
        // Kaava P11: xterm.js's `setgLevel`.
        self.charset = self.grid.cursor.charsets[index];
    }

    #[inline]
    fn set_cursor_style(&mut self, style: Option<CursorStyle>) {
        trace!("Setting cursor style {style:?}");
        self.cursor_style = style;

        // Notify UI about blinking changes.
        self.event_proxy.send_event(Event::CursorBlinkingChange);
    }

    #[inline]
    fn set_cursor_shape(&mut self, shape: CursorShape) {
        trace!("Setting cursor shape {shape:?}");

        let style = self.cursor_style.get_or_insert(self.config.default_cursor_style);
        style.shape = shape;
    }

    #[inline]
    fn set_title(&mut self, title: Option<String>) {
        trace!("Setting title to '{title:?}'");

        // Kaava P19: a new string, not `clone_from`, which kept a long title's buffer under a
        // short one.
        self.title = title.clone();

        let title_event = match title {
            Some(title) => Event::Title(title),
            None => Event::ResetTitle,
        };

        self.event_proxy.send_event(title_event);
    }

    #[inline]
    fn push_title(&mut self) {
        trace!("Pushing '{:?}' onto title stack", self.title);

        // Kaava P19: xterm.js 6.0.0 ignores `CSI 22 t` / `CSI 23 t` unless its `windowOptions`
        // allow them (`paramToWindowOption`), and Kaava's terminals allow none: no title stack.
        if self.config.xterm_js {
            return;
        }

        if self.title_stack.len() >= TITLE_STACK_MAX_DEPTH {
            let removed = self.title_stack.remove(0);
            trace!(
                "Removing '{removed:?}' from bottom of title stack that exceeds its maximum depth"
            );
        }

        self.title_stack.push(self.title.clone());
    }

    #[inline]
    fn pop_title(&mut self) {
        trace!("Attempting to pop title from stack...");

        // Kaava P19: see `push_title`.
        if self.config.xterm_js {
            return;
        }

        if let Some(popped) = self.title_stack.pop() {
            trace!("Title '{popped:?}' popped from stack");
            self.set_title(popped);
        }
    }

    #[inline]
    fn text_area_size_pixels(&mut self) {
        self.event_proxy.send_event(Event::TextAreaSizeRequest(Arc::new(move |window_size| {
            let height = window_size.num_lines * window_size.cell_height;
            let width = window_size.num_cols * window_size.cell_width;
            format!("\x1b[4;{height};{width}t")
        })));
    }

    #[inline]
    fn text_area_size_chars(&mut self) {
        let text = format!("\x1b[8;{};{}t", self.screen_lines(), self.columns());
        self.event_proxy.send_event(Event::PtyWrite(text));
    }
}

/// The state of the [`Mode`] and [`PrivateMode`].
#[repr(u8)]
#[derive(Debug, Clone, Copy)]
enum ModeState {
    /// The mode is not supported.
    NotSupported = 0,
    /// The mode is currently set.
    Set = 1,
    /// The mode is currently not set.
    Reset = 2,
}

impl From<bool> for ModeState {
    fn from(value: bool) -> Self {
        if value { Self::Set } else { Self::Reset }
    }
}

/// Terminal version for escape sequence reports.
///
/// This returns the current terminal version as a unique number based on alacritty_terminal's
/// semver version. The different versions are padded to ensure that a higher semver version will
/// always report a higher version number.
fn version_number(mut version: &str) -> usize {
    if let Some(separator) = version.rfind('-') {
        version = &version[..separator];
    }

    let mut version_number = 0;

    let semver_versions = version.split('.');
    for (i, semver_version) in semver_versions.rev().enumerate() {
        let semver_number = semver_version.parse::<usize>().unwrap_or(0);
        version_number += usize::pow(100, i as u32) * semver_number;
    }

    version_number
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardType {
    Clipboard,
    Selection,
}

struct TabStops {
    tabs: Vec<bool>,
}

impl TabStops {
    #[inline]
    fn new(columns: usize) -> TabStops {
        TabStops { tabs: (0..columns).map(|i| i % INITIAL_TABSTOPS == 0).collect() }
    }

    /// Remove all tabstops.
    #[inline]
    fn clear_all(&mut self) {
        unsafe {
            ptr::write_bytes(self.tabs.as_mut_ptr(), 0, self.tabs.len());
        }
    }

    /// Kaava P16: xterm.js's `Buffer.setupTabStops(cols)` after a resize to `columns`: from the
    /// stop before the new width (`prevStop`, which looks from two columns before it), a stop every
    /// 8 columns. Stops past the width are kept, as xterm.js's `tabs` object keeps them.
    fn xterm_setup(&mut self, columns: usize) {
        if self.tabs.len() < columns {
            self.tabs.resize(columns, false);
        }
        let stop = |x: usize| self.tabs.get(x).copied().unwrap_or(false);
        let mut i = columns;
        if !stop(i) {
            // `prevStop(i)`: `for (x--; !this.tabs[--x] && x > 0;)`, then clamped.
            let mut x = i as isize - 1;
            loop {
                x -= 1;
                if x <= 0 || stop(x as usize) {
                    break;
                }
            }
            i = if x >= columns as isize { columns - 1 } else { x.max(0) as usize };
        }
        while i < columns {
            self.tabs[i] = true;
            i += INITIAL_TABSTOPS;
        }
    }

    /// Increase tabstop capacity.
    #[inline]
    fn resize(&mut self, columns: usize) {
        let mut index = self.tabs.len();
        self.tabs.resize_with(columns, || {
            let is_tabstop = index % INITIAL_TABSTOPS == 0;
            index += 1;
            is_tabstop
        });
    }
}

impl Index<Column> for TabStops {
    type Output = bool;

    fn index(&self, index: Column) -> &bool {
        &self.tabs[index.0]
    }
}

impl IndexMut<Column> for TabStops {
    fn index_mut(&mut self, index: Column) -> &mut bool {
        self.tabs.index_mut(index.0)
    }
}

/// Terminal cursor rendering information.
#[derive(Copy, Clone, PartialEq, Eq)]
pub struct RenderableCursor {
    pub shape: CursorShape,
    pub point: Point,
}

impl RenderableCursor {
    fn new<T>(term: &Term<T>) -> Self {
        // Cursor position.
        let vi_mode = term.mode().contains(TermMode::VI);
        let mut point = if vi_mode { term.vi_mode_cursor.point } else { term.grid.cursor.point };
        if term.grid[point].flags.contains(Flags::WIDE_CHAR_SPACER) {
            point.column -= 1;
        }

        // Cursor shape.
        let shape = if !vi_mode && !term.mode().contains(TermMode::SHOW_CURSOR) {
            CursorShape::Hidden
        } else {
            term.cursor_style().shape
        };

        Self { shape, point }
    }
}

/// Visible terminal content.
///
/// This contains all content required to render the current terminal view.
pub struct RenderableContent<'a> {
    pub display_iter: GridIterator<'a, Cell>,
    pub selection: Option<SelectionRange>,
    pub cursor: RenderableCursor,
    pub display_offset: usize,
    pub colors: &'a color::Colors,
    pub mode: TermMode,
}

impl<'a> RenderableContent<'a> {
    fn new<T>(term: &'a Term<T>) -> Self {
        Self {
            display_iter: term.grid().display_iter(),
            display_offset: term.grid().display_offset(),
            cursor: RenderableCursor::new(term),
            selection: term.selection.as_ref().and_then(|s| s.to_range(term)),
            colors: &term.colors,
            mode: *term.mode(),
        }
    }
}

/// Terminal test helpers.
pub mod test {
    use super::*;

    #[cfg(feature = "serde")]
    use serde::{Deserialize, Serialize};

    use crate::event::VoidListener;

    #[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
    pub struct TermSize {
        pub columns: usize,
        pub screen_lines: usize,
    }

    impl TermSize {
        pub fn new(columns: usize, screen_lines: usize) -> Self {
            Self { columns, screen_lines }
        }
    }

    impl Dimensions for TermSize {
        fn total_lines(&self) -> usize {
            self.screen_lines()
        }

        fn screen_lines(&self) -> usize {
            self.screen_lines
        }

        fn columns(&self) -> usize {
            self.columns
        }
    }

    /// Construct a terminal from its content as string.
    ///
    /// A `\n` will break line and `\r\n` will break line without wrapping.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use alacritty_terminal::term::test::mock_term;
    ///
    /// // Create a terminal with the following cells:
    /// //
    /// // [h][e][l][l][o] <- WRAPLINE flag set
    /// // [:][)][ ][ ][ ]
    /// // [t][e][s][t][ ]
    /// mock_term(
    ///     "\
    ///     hello\n:)\r\ntest",
    /// );
    /// ```
    pub fn mock_term(content: &str) -> Term<VoidListener> {
        let lines: Vec<&str> = content.split('\n').collect();
        let num_cols = lines
            .iter()
            .map(|line| line.chars().filter(|c| *c != '\r').map(|c| c.width().unwrap()).sum())
            .max()
            .unwrap_or(0);

        // Create terminal with the appropriate dimensions.
        let size = TermSize::new(num_cols, lines.len());
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Fill terminal with content.
        for (line, text) in lines.iter().enumerate() {
            let line = Line(line as i32);
            if !text.ends_with('\r') && line + 1 != lines.len() {
                term.grid[line][Column(num_cols - 1)].flags.insert(Flags::WRAPLINE);
            }

            let mut index = 0;
            for c in text.chars().take_while(|c| *c != '\r') {
                term.grid[line][Column(index)].c = c;

                // Handle fullwidth characters.
                let width = c.width().unwrap();
                if width == 2 {
                    term.grid[line][Column(index)].flags.insert(Flags::WIDE_CHAR);
                    term.grid[line][Column(index + 1)].flags.insert(Flags::WIDE_CHAR_SPACER);
                }

                index += width;
            }
        }

        term
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::mem;

    use crate::event::VoidListener;
    use crate::grid::{Grid, Scroll};
    use crate::index::{Column, Point, Side};
    use crate::selection::{Selection, SelectionType};
    use crate::term::cell::{Cell, Flags};
    use crate::term::test::TermSize;
    use crate::vte::ansi::{self, CharsetIndex, Handler, StandardCharset};

    #[test]
    fn scroll_display_page_up() {
        let size = TermSize::new(5, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 11 lines of scrollback.
        for _ in 0..20 {
            term.newline();
        }

        // Scrollable amount to top is 11.
        term.scroll_display(Scroll::PageUp);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-1), Column(0)));
        assert_eq!(term.grid.display_offset(), 10);

        // Scrollable amount to top is 1.
        term.scroll_display(Scroll::PageUp);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-2), Column(0)));
        assert_eq!(term.grid.display_offset(), 11);

        // Scrollable amount to top is 0.
        term.scroll_display(Scroll::PageUp);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-2), Column(0)));
        assert_eq!(term.grid.display_offset(), 11);
    }

    #[test]
    fn scroll_display_page_down() {
        let size = TermSize::new(5, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 11 lines of scrollback.
        for _ in 0..20 {
            term.newline();
        }

        // Change display_offset to topmost.
        term.grid_mut().scroll_display(Scroll::Top);
        term.vi_mode_cursor = ViModeCursor::new(Point::new(Line(-11), Column(0)));

        // Scrollable amount to bottom is 11.
        term.scroll_display(Scroll::PageDown);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-1), Column(0)));
        assert_eq!(term.grid.display_offset(), 1);

        // Scrollable amount to bottom is 1.
        term.scroll_display(Scroll::PageDown);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(0)));
        assert_eq!(term.grid.display_offset(), 0);

        // Scrollable amount to bottom is 0.
        term.scroll_display(Scroll::PageDown);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(0)));
        assert_eq!(term.grid.display_offset(), 0);
    }

    #[test]
    fn simple_selection_works() {
        let size = TermSize::new(5, 5);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let grid = term.grid_mut();
        for i in 0..4 {
            if i == 1 {
                continue;
            }

            grid[Line(i)][Column(0)].c = '"';

            for j in 1..4 {
                grid[Line(i)][Column(j)].c = 'a';
            }

            grid[Line(i)][Column(4)].c = '"';
        }
        grid[Line(2)][Column(0)].c = ' ';
        grid[Line(2)][Column(4)].c = ' ';
        grid[Line(2)][Column(4)].flags.insert(Flags::WRAPLINE);
        grid[Line(3)][Column(0)].c = ' ';

        // Multiple lines contain an empty line.
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Point { line: Line(0), column: Column(0) },
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(2), column: Column(4) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\"aaa\"\n\n aaa ")));

        // A wrapline.
        term.selection = Some(Selection::new(
            SelectionType::Simple,
            Point { line: Line(2), column: Column(0) },
            Side::Left,
        ));
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(4) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from(" aaa  aaa\"")));
    }

    #[test]
    fn semantic_selection_works() {
        let size = TermSize::new(5, 3);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut grid: Grid<Cell> = Grid::new(3, 5, 0);
        for i in 0..5 {
            for j in 0..2 {
                grid[Line(j)][Column(i)].c = 'a';
            }
        }
        grid[Line(0)][Column(0)].c = '"';
        grid[Line(0)][Column(3)].c = '"';
        grid[Line(1)][Column(2)].c = '"';
        grid[Line(0)][Column(4)].flags.insert(Flags::WRAPLINE);

        let mut escape_chars = String::from("\"");

        mem::swap(&mut term.grid, &mut grid);
        mem::swap(&mut term.config.semantic_escape_chars, &mut escape_chars);

        {
            term.selection = Some(Selection::new(
                SelectionType::Semantic,
                Point { line: Line(0), column: Column(1) },
                Side::Left,
            ));
            assert_eq!(term.selection_to_string(), Some(String::from("aa")));
        }

        {
            term.selection = Some(Selection::new(
                SelectionType::Semantic,
                Point { line: Line(0), column: Column(4) },
                Side::Left,
            ));
            assert_eq!(term.selection_to_string(), Some(String::from("aaa")));
        }

        {
            term.selection = Some(Selection::new(
                SelectionType::Semantic,
                Point { line: Line(1), column: Column(1) },
                Side::Left,
            ));
            assert_eq!(term.selection_to_string(), Some(String::from("aaa")));
        }
    }

    #[test]
    fn line_selection_works() {
        let size = TermSize::new(5, 1);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let mut grid: Grid<Cell> = Grid::new(1, 5, 0);
        for i in 0..5 {
            grid[Line(0)][Column(i)].c = 'a';
        }
        grid[Line(0)][Column(0)].c = '"';
        grid[Line(0)][Column(3)].c = '"';

        mem::swap(&mut term.grid, &mut grid);

        term.selection = Some(Selection::new(
            SelectionType::Lines,
            Point { line: Line(0), column: Column(3) },
            Side::Left,
        ));
        assert_eq!(term.selection_to_string(), Some(String::from("\"aa\"a\n")));
    }

    #[test]
    fn block_selection_works() {
        let size = TermSize::new(5, 5);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let grid = term.grid_mut();
        for i in 1..4 {
            grid[Line(i)][Column(0)].c = '"';

            for j in 1..4 {
                grid[Line(i)][Column(j)].c = 'a';
            }

            grid[Line(i)][Column(4)].c = '"';
        }
        grid[Line(2)][Column(2)].c = ' ';
        grid[Line(2)][Column(4)].flags.insert(Flags::WRAPLINE);
        grid[Line(3)][Column(4)].c = ' ';

        term.selection = Some(Selection::new(
            SelectionType::Block,
            Point { line: Line(0), column: Column(3) },
            Side::Left,
        ));

        // The same column.
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(3) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\na\na\na")));

        // The first column.
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(0) }, Side::Left);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\n\"aa\n\"a\n\"aa")));

        // The last column.
        if let Some(s) = term.selection.as_mut() {
            s.update(Point { line: Line(3), column: Column(4) }, Side::Right);
        }
        assert_eq!(term.selection_to_string(), Some(String::from("\na\"\na\"\na")));
    }

    /// Check that the grid can be serialized back and forth losslessly.
    ///
    /// This test is in the term module as opposed to the grid since we want to
    /// test this property with a T=Cell.
    #[test]
    #[cfg(feature = "serde")]
    fn grid_serde() {
        let grid: Grid<Cell> = Grid::new(24, 80, 0);
        let serialized = serde_json::to_string(&grid).expect("ser");
        let deserialized = serde_json::from_str::<Grid<Cell>>(&serialized).expect("de");

        assert_eq!(deserialized, grid);
    }

    #[test]
    fn input_line_drawing_character() {
        let size = TermSize::new(7, 17);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let cursor = Point::new(Line(0), Column(0));
        term.configure_charset(CharsetIndex::G0, StandardCharset::SpecialCharacterAndLineDrawing);
        term.input('a');

        assert_eq!(term.grid()[cursor].c, '▒');
    }

    #[test]
    fn clearing_viewport_keeps_history_position() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Change the display area.
        term.scroll_display(Scroll::Top);

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the viewport.
        term.clear_screen(ansi::ClearMode::All);

        assert_eq!(term.grid.display_offset(), 10);
    }

    #[test]
    fn clearing_viewport_with_vi_mode_keeps_history_position() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Enable vi mode.
        term.toggle_vi_mode();

        // Change the display area and the vi cursor position.
        term.scroll_display(Scroll::Top);
        term.vi_mode_cursor.point = Point::new(Line(-5), Column(3));

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the viewport.
        term.clear_screen(ansi::ClearMode::All);

        assert_eq!(term.grid.display_offset(), 10);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-5), Column(3)));
    }

    #[test]
    fn clearing_scrollback_resets_display_offset() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Change the display area.
        term.scroll_display(Scroll::Top);

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the scrollback buffer.
        term.clear_screen(ansi::ClearMode::Saved);

        assert_eq!(term.grid.display_offset(), 0);
    }

    #[test]
    fn clearing_scrollback_sets_vi_cursor_into_viewport() {
        let size = TermSize::new(10, 20);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..29 {
            term.newline();
        }

        // Enable vi mode.
        term.toggle_vi_mode();

        // Change the display area and the vi cursor position.
        term.scroll_display(Scroll::Top);
        term.vi_mode_cursor.point = Point::new(Line(-5), Column(3));

        assert_eq!(term.grid.display_offset(), 10);

        // Clear the scrollback buffer.
        term.clear_screen(ansi::ClearMode::Saved);

        assert_eq!(term.grid.display_offset(), 0);
        assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(3)));
    }

    #[test]
    fn clear_saved_lines() {
        let size = TermSize::new(7, 17);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Add one line of scrollback.
        term.grid.scroll_up(&(Line(0)..Line(1)), 1);

        // Clear the history.
        term.clear_screen(ansi::ClearMode::Saved);

        // Make sure that scrolling does not change the grid.
        let mut scrolled_grid = term.grid.clone();
        scrolled_grid.scroll_display(Scroll::Top);

        // Truncate grids for comparison.
        scrolled_grid.truncate();
        term.grid.truncate();

        assert_eq!(term.grid, scrolled_grid);
    }

    #[test]
    fn vi_cursor_keep_pos_on_scrollback_buffer() {
        let size = TermSize::new(5, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 11 lines of scrollback.
        for _ in 0..20 {
            term.newline();
        }

        // Enable vi mode.
        term.toggle_vi_mode();

        term.scroll_display(Scroll::Top);
        term.vi_mode_cursor.point.line = Line(-11);

        term.linefeed();
        assert_eq!(term.vi_mode_cursor.point.line, Line(-12));
    }

    #[test]
    fn grow_lines_updates_active_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Increase visible lines.
        size.screen_lines = 30;
        term.resize(size);

        assert_eq!(term.history_size(), 0);
        assert_eq!(term.grid.cursor.point, Point::new(Line(19), Column(0)));
    }

    #[test]
    fn grow_lines_updates_inactive_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Enter alt screen.
        term.set_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        // Increase visible lines.
        size.screen_lines = 30;
        term.resize(size);

        // Leave alt screen.
        term.unset_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        assert_eq!(term.history_size(), 0);
        assert_eq!(term.grid.cursor.point, Point::new(Line(19), Column(0)));
    }

    #[test]
    fn shrink_lines_updates_active_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Increase visible lines.
        size.screen_lines = 5;
        term.resize(size);

        assert_eq!(term.history_size(), 15);
        assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
    }

    #[test]
    fn shrink_lines_updates_inactive_cursor_pos() {
        let mut size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Create 10 lines of scrollback.
        for _ in 0..19 {
            term.newline();
        }
        assert_eq!(term.history_size(), 10);
        assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

        // Enter alt screen.
        term.set_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        // Increase visible lines.
        size.screen_lines = 5;
        term.resize(size);

        // Leave alt screen.
        term.unset_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

        assert_eq!(term.history_size(), 15);
        assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
    }

    #[test]
    fn damage_public_usage() {
        let size = TermSize::new(10, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        // Reset terminal for partial damage tests since it's initialized as fully damaged.
        term.reset_damage();

        // Test that we damage input form [`Term::input`].

        let left = term.grid.cursor.point.column.0;
        term.input('d');
        term.input('a');
        term.input('m');
        term.input('a');
        term.input('g');
        term.input('e');
        let right = term.grid.cursor.point.column.0;

        let mut damaged_lines = match term.damage() {
            TermDamage::Full => panic!("Expected partial damage, however got Full"),
            TermDamage::Partial(damaged_lines) => damaged_lines,
        };
        assert_eq!(damaged_lines.next(), Some(LineDamageBounds { line: 0, left, right }));
        assert_eq!(damaged_lines.next(), None);
        term.reset_damage();

        // Create scrollback.
        for _ in 0..20 {
            term.newline();
        }

        match term.damage() {
            TermDamage::Full => (),
            TermDamage::Partial(_) => panic!("Expected Full damage, however got Partial "),
        };
        term.reset_damage();

        term.scroll_display(Scroll::Delta(10));
        term.reset_damage();

        // No damage when scrolled into viewport.
        for idx in 0..term.columns() {
            term.goto(idx as i32, idx);
        }
        let mut damaged_lines = match term.damage() {
            TermDamage::Full => panic!("Expected partial damage, however got Full"),
            TermDamage::Partial(damaged_lines) => damaged_lines,
        };
        assert_eq!(damaged_lines.next(), None);

        // Scroll back into the viewport, so we have 2 visible lines which terminal can write
        // to.
        term.scroll_display(Scroll::Delta(-2));
        term.reset_damage();

        term.goto(0, 0);
        term.goto(1, 0);
        term.goto(2, 0);
        let display_offset = term.grid().display_offset();
        let mut damaged_lines = match term.damage() {
            TermDamage::Full => panic!("Expected partial damage, however got Full"),
            TermDamage::Partial(damaged_lines) => damaged_lines,
        };
        assert_eq!(
            damaged_lines.next(),
            Some(LineDamageBounds { line: display_offset, left: 0, right: 0 })
        );
        assert_eq!(
            damaged_lines.next(),
            Some(LineDamageBounds { line: display_offset + 1, left: 0, right: 0 })
        );
        assert_eq!(damaged_lines.next(), None);
    }

    #[test]
    fn damage_cursor_movements() {
        let size = TermSize::new(10, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);
        let num_cols = term.columns();
        // Reset terminal for partial damage tests since it's initialized as fully damaged.
        term.reset_damage();

        term.goto(1, 1);

        // NOTE While we can use `[Term::damage]` to access terminal damage information, in the
        // following tests we will be accessing `term.damage.lines` directly to avoid adding extra
        // damage information (like cursor and Vi cursor), which we're not testing.

        assert_eq!(term.damage.lines[0], LineDamageBounds { line: 0, left: 0, right: 0 });
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 1 });
        term.damage.reset(num_cols);

        term.move_forward(3);
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 4 });
        term.damage.reset(num_cols);

        term.move_backward(8);
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 0, right: 4 });
        term.goto(5, 5);
        term.damage.reset(num_cols);

        term.backspace();
        term.backspace();
        assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 5 });
        term.damage.reset(num_cols);

        term.move_up(1);
        assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 3 });
        assert_eq!(term.damage.lines[4], LineDamageBounds { line: 4, left: 3, right: 3 });
        term.damage.reset(num_cols);

        term.move_down(1);
        term.move_down(1);
        assert_eq!(term.damage.lines[4], LineDamageBounds { line: 4, left: 3, right: 3 });
        assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 3 });
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
        term.damage.reset(num_cols);

        term.wrapline();
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 0 });
        term.move_forward(3);
        term.move_up(1);
        term.damage.reset(num_cols);

        term.linefeed();
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 3, right: 3 });
        term.damage.reset(num_cols);

        term.carriage_return();
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 3 });
        term.damage.reset(num_cols);

        term.erase_chars(5);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 5 });
        term.damage.reset(num_cols);

        term.delete_chars(3);
        let right = term.columns() - 1;
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right });
        term.move_forward(term.columns());
        term.damage.reset(num_cols);

        term.move_backward_tabs(1);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right });
        term.save_cursor_position();
        term.goto(1, 1);
        term.damage.reset(num_cols);

        term.restore_cursor_position();
        assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 1 });
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right: 8 });
        term.damage.reset(num_cols);

        term.clear_line(ansi::LineClearMode::All);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right });
        term.damage.reset(num_cols);

        term.clear_line(ansi::LineClearMode::Left);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 8 });
        term.damage.reset(num_cols);

        term.clear_line(ansi::LineClearMode::Right);
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right });
        term.damage.reset(num_cols);

        term.reverse_index();
        assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right: 8 });
        assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 8, right: 8 });
    }

    #[test]
    fn full_damage() {
        let size = TermSize::new(100, 10);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        assert!(term.damage.full);
        for _ in 0..20 {
            term.newline();
        }
        term.reset_damage();

        term.clear_screen(ansi::ClearMode::Above);
        assert!(term.damage.full);
        term.reset_damage();

        term.scroll_display(Scroll::Top);
        assert!(term.damage.full);
        term.reset_damage();

        // Sequential call to scroll display without doing anything shouldn't damage.
        term.scroll_display(Scroll::Top);
        assert!(!term.damage.full);
        term.reset_damage();

        term.set_options(Config::default());
        assert!(term.damage.full);
        term.reset_damage();

        term.scroll_down_relative(Line(5), 2);
        assert!(term.damage.full);
        term.reset_damage();

        term.scroll_up_relative(Line(3), 2);
        assert!(term.damage.full);
        term.reset_damage();

        term.deccolm();
        assert!(term.damage.full);
        term.reset_damage();

        term.decaln();
        assert!(term.damage.full);
        term.reset_damage();

        term.set_mode(NamedMode::Insert.into());
        // Just setting `Insert` mode shouldn't mark terminal as damaged.
        assert!(!term.damage.full);
        term.reset_damage();

        let color_index = 257;
        term.set_color(color_index, Rgb::default());
        assert!(term.damage.full);
        term.reset_damage();

        // Setting the same color once again shouldn't trigger full damage.
        term.set_color(color_index, Rgb::default());
        assert!(!term.damage.full);

        term.reset_color(color_index);
        assert!(term.damage.full);
        term.reset_damage();

        // We shouldn't trigger fully damage when cursor gets update.
        term.set_color(NamedColor::Cursor as usize, Rgb::default());
        assert!(!term.damage.full);

        // However requesting terminal damage should mark terminal as fully damaged in `Insert`
        // mode.
        let _ = term.damage();
        assert!(term.damage.full);
        term.reset_damage();

        term.unset_mode(NamedMode::Insert.into());
        assert!(term.damage.full);
        term.reset_damage();

        // Keep this as a last check, so we don't have to deal with restoring from alt-screen.
        term.swap_alt();
        assert!(term.damage.full);
        term.reset_damage();

        let size = TermSize::new(10, 10);
        term.resize(size);
        assert!(term.damage.full);
    }

    #[test]
    fn window_title() {
        let size = TermSize::new(7, 17);
        let mut term = Term::new(Config::default(), &size, VoidListener);

        // Title None by default.
        assert_eq!(term.title, None);

        // Title can be set.
        term.set_title(Some("Test".into()));
        assert_eq!(term.title, Some("Test".into()));

        // Title can be pushed onto stack.
        term.push_title();
        term.set_title(Some("Next".into()));
        assert_eq!(term.title, Some("Next".into()));
        assert_eq!(term.title_stack.first().unwrap(), &Some("Test".into()));

        // Title can be popped from stack and set as the window title.
        term.pop_title();
        assert_eq!(term.title, Some("Test".into()));
        assert!(term.title_stack.is_empty());

        // Title stack doesn't grow infinitely.
        for _ in 0..4097 {
            term.push_title();
        }
        assert_eq!(term.title_stack.len(), 4096);

        // Title and title stack reset when terminal state is reset.
        term.push_title();
        term.reset_state();
        assert_eq!(term.title, None);
        assert!(term.title_stack.is_empty());

        // Title stack pops back to default.
        term.title = None;
        term.push_title();
        term.set_title(Some("Test".into()));
        term.pop_title();
        assert_eq!(term.title, None);

        // Title can be reset to default.
        term.title = Some("Test".into());
        term.set_title(None);
        assert_eq!(term.title, None);
    }

    #[test]
    fn parse_cargo_version() {
        assert!(version_number(env!("CARGO_PKG_VERSION")) >= 10_01);
        assert_eq!(version_number("0.0.1-dev"), 1);
        assert_eq!(version_number("0.1.2-dev"), 1_02);
        assert_eq!(version_number("1.2.3-dev"), 1_02_03);
        assert_eq!(version_number("999.99.99"), 9_99_99_99);
    }
}
