//! Peek's messages (the Spy plan, Task 6; [`FEATURE_PEEK`]): a live picture of a session's
//! screen, from the supervisor's headless engine, as rows of style runs (the plan's D5), never a VT
//! stream. The same picture ([`PeekScreen`]) is what a stored timeline frame is drawn from
//! (`kaava-supervisor`'s `peek::screen`), so one renderer draws both.
//!
//! - **A screen** is the visible screen only (the alternate screen when the program is on it):
//!   its size, the cursor if it is shown, a table of styles and, per row, its runs.
//! - **A run** is `[col, cells, style, text]`: its first column, its width in cells, its style's
//!   index in the table, and its text (a wide glyph is one char over two cells; a combining mark
//!   joins the char before it). Columns not covered by a run are blank in the default style.
//! - **A style** is `[fg, bg, attrs]`. A colour is `null` (the terminal's own foreground or
//!   background), a palette index 0-255, or `"#rrggbb"`. `attrs` is [`BOLD`], [`DIM`], ...

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands
/// [`crate::ClientMsg::PeekStart`] and [`crate::ClientMsg::PeekStop`] and sends
/// [`crate::ServerMsg::Peek`].
pub const FEATURE_PEEK: &str = "peek";
/// The most peeks one connection may hold at once: one Peek and a grid of 3 tiles.
pub const MAX_PEEKS: usize = 4;
/// The most frames a second a peek may ask for.
pub const MAX_PEEK_FPS: u8 = 4;

pub const BOLD: u8 = 1;
pub const DIM: u8 = 2;
pub const ITALIC: u8 = 4;
pub const UNDERLINE: u8 = 8;
pub const INVERSE: u8 = 16;
pub const STRIKE: u8 = 32;
pub const HIDDEN: u8 = 64;

/// A colour as the picture draws it: on the wire `null`, `0`-`255` or `"#rrggbb"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PeekColour {
    /// The terminal's own foreground or background.
    #[default]
    Default,
    /// A palette index.
    Index(u8),
    Rgb(u8, u8, u8),
}

impl Serialize for PeekColour {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match *self {
            PeekColour::Default => s.serialize_none(),
            PeekColour::Index(i) => s.serialize_u8(i),
            PeekColour::Rgb(r, g, b) => s.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}")),
        }
    }
}

impl<'de> Deserialize<'de> for PeekColour {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Index(u8),
            Rgb(String),
        }
        let bad = || serde::de::Error::custom("a colour is null, 0-255 or \"#rrggbb\"");
        Ok(match Option::<Wire>::deserialize(d).map_err(|_| bad())? {
            None => PeekColour::Default,
            Some(Wire::Index(i)) => PeekColour::Index(i),
            Some(Wire::Rgb(s)) => {
                let hex = s.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())).ok_or_else(bad)?;
                let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
                PeekColour::Rgb(byte(0)?, byte(2)?, byte(4)?)
            }
        })
    }
}

/// A run's style: `[fg, bg, attrs]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct PeekStyle(pub PeekColour, pub PeekColour, pub u8);

/// Cells of one style, side by side: `[col, cells, style, text]`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeekRun(pub u16, pub u16, pub u32, pub String);

/// Its `Debug` never shows the text: a run is part of a session's screen.
impl std::fmt::Debug for PeekRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PeekRun({}, {}, {}, <{} chars>)", self.0, self.1, self.2, self.3.chars().count())
    }
}

/// The visible screen, as rows of runs (see the module docs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeekScreen {
    pub cols: u16,
    pub rows: u16,
    /// The program is on the alternate screen (sent only when true).
    #[serde(default, skip_serializing_if = "is_false")]
    pub alt: bool,
    /// The cursor, `[col, row]`, while it is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<[u16; 2]>,
    pub styles: Vec<PeekStyle>,
    /// One per row, top first.
    pub lines: Vec<Vec<PeekRun>>,
}

fn is_false(b: &bool) -> bool {
    !*b
}
