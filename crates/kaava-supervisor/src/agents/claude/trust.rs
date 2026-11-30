//! Claude Code's first-run folder trust dialog, read from a tab's screen (the composer's guard: a
//! held first prompt is never typed while it shows; Kaava never answers it).
//!
//! In a folder Claude Code has not trusted it draws, on the normal screen and before its pid file
//! or title exist (docs/research/2026-11-24-claude-terminal-signals.md, sample 1a; C§4 of the
//! sessions research):
//!
//! ```text
//!  Accessing workspace:
//!  …
//!  Quick safety check: Is this a project you created or one you trust? …
//!  ❯ 1. Yes, I trust this folder
//!    2. No, exit
//!  Enter to confirm · Esc to cancel
//! ```
//!
//! The rule is its **text**, never its colours: a visible row holds the trust question's answer
//! ("Yes, I trust this folder", or the older "Do you trust the files in this folder?") **and** a
//! visible row holds "Enter to confirm". Rows are read cell by cell with blank cells as spaces
//! (Claude Code moves the cursor over the gaps between words), and runs of spaces count as one.
//! Only the visible screen is read: once Claude Code draws its prompt (the alternate screen, or
//! its inline frame drawn over the dialog's rows) the dialog no longer shows.
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{Term, cell::Flags},
};

/// The trust question, any of its spellings (lower case, single spaces).
const QUESTION: &[&str] = &["yes, i trust this folder", "do you trust the files in this folder"];
/// The dialog's footer (lower case, single spaces).
const FOOTER: &str = "enter to confirm";

/// Whether `term`'s visible screen shows Claude Code's folder trust dialog.
pub fn shown<T>(term: &Term<T>) -> bool {
    let grid = term.grid();
    let (cols, rows) = (grid.columns(), grid.screen_lines());
    let (mut question, mut footer) = (false, false);
    let mut text = String::with_capacity(cols);
    for y in 0..rows as i32 {
        let row = &grid[Line(y)];
        text.clear();
        let mut space = true;
        for x in 0..cols {
            let cell = &row[Column(x)];
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let c = if cell.c == '\0' || cell.c.is_whitespace() { ' ' } else { cell.c };
            if c == ' ' {
                if !space {
                    text.push(' ');
                }
                space = true;
            } else {
                text.extend(c.to_lowercase());
                space = false;
            }
        }
        question |= QUESTION.iter().any(|q| text.contains(q));
        footer |= text.contains(FOOTER);
        if question && footer {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    fn screen(bytes: &[u8]) -> Engine {
        let mut e = Engine::new(120, 32);
        e.feed(bytes);
        e.settle();
        e
    }

    /// Claude Code 2.1.330's dialog as it drew it (tests/fixtures/claude-signals, `kaava-env-turns`:
    /// the gaps between words are cursor moves, the choice marker a colour).
    const DIALOG: &[u8] = b"\x1b]0;claude\x07\x1b[?25l\x1b[2J\x1b[H Accessing workspace:\r\n\r\n Quick\x1b[1Csafety\x1b[1Ccheck:\r\n\r\n \x1b[38;2;177;185;249m\xe2\x9d\xaf\x1b[4G1.\x1b[1CYes,\x1b[1CI\x1b[1Ctrust\x1b[1Cthis\x1b[1Cfolder\x1b[39m\r\n \x1b[4G2.\x1b[1CNo,\x1b[1Cexit\r\n\r\n Enter\x1b[1Cto\x1b[1Cconfirm\x1b[1C\xc2\xb7\x1b[1CEsc\x1b[1Cto\x1b[1Ccancel\r\n";

    #[test]
    fn the_dialog_is_seen_by_its_text() {
        assert!(shown(screen(DIALOG).term()));
        // The older wording.
        assert!(shown(screen(b" Do you trust the files in this folder?\r\n\r\n > Yes, proceed\r\n   No, exit\r\n\r\n Enter to confirm \xc2\xb7 Esc to exit\r\n").term()));
    }

    /// The recording itself (2.1.330, 120 columns): the dialog from its footer on, through the
    /// user's choice of "Yes, I trust this folder"; then Claude Code erases its rows (`ESC[2K`
    /// each) and enters its alternate screen: gone.
    #[test]
    fn the_recorded_dialog_shows_until_the_prompt_is_drawn() {
        let rec: &[u8] = include_bytes!("../../../tests/fixtures/claude-signals/kaava-env-turns.bin");
        let find = |n: &[u8]| rec.windows(n.len()).position(|w| w == n).unwrap();
        let (footer, erased, alt) = (find(b"Enter"), find(b"\x1b[2K"), find(b"\x1b[?1049h"));
        assert!(footer < erased && erased < alt);
        let mut e = Engine::new(120, 32);
        let upto =|e: &mut Engine, from: usize, to: usize| {
            e.feed(&rec[from..to]);
            e.settle();
            shown(e.term())
        };
        assert!(!upto(&mut e, 0, footer), "drawn up to its footer only");
        assert!(upto(&mut e, footer, erased), "the whole dialog, its choice moved to Yes");
        assert!(!upto(&mut e, erased, alt), "its rows erased");
        assert!(!upto(&mut e, alt, alt + 400), "Claude at its prompt");
    }

    #[test]
    fn half_a_dialog_or_the_words_elsewhere_are_not_the_dialog() {
        // Its question without its footer (it is still being drawn), and the footer alone (a
        // picker's, a permission's).
        assert!(!shown(screen(b" 1. Yes, I trust this folder\r\n").term()));
        assert!(!shown(screen(b" Enter to confirm \xc2\xb7 Esc to cancel\r\n").term()));
        // The prompt: nothing of the dialog.
        assert!(!shown(screen(b"\x1b]2;\xe2\x9c\xb3 Claude Code\x07> \x1b[?25h").term()));
    }

    #[test]
    fn once_claude_draws_its_prompt_the_dialog_is_gone() {
        // The full-screen renderer: the alternate screen.
        let mut e = screen(DIALOG);
        e.feed(b"\x1b[?1049h\x1b[H> \x1b[?25h");
        e.settle();
        assert!(!shown(e.term()));
        // The inline renderer: the dialog's rows cleared and the prompt drawn over them.
        let mut e = screen(DIALOG);
        e.feed(b"\x1b[H\x1b[J> ");
        e.settle();
        assert!(!shown(e.term()));
    }
}
