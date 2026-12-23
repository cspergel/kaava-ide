//! A shell's commands as a phone shows them (docs/design/phone-remote/DESIGN.md, "Shells as commands"):
//! what each printed, from the prompt hook's marks (OSC 133, 633;E and 9;9:
//! [`crate::vt::ShellMark`]). A shell without the hook has none, and keeps its terminal.
//!
//! - **What is kept** is the bytes between a command's start and its end, not rows of the tab's
//!   screen: a resize or a cleared screen moves those, and would mix one command with the next. The
//!   newest [`KEEP`] bytes of each, [`KEEP_ALL`] and [`MOST`] commands of a shell.
//! - **Drawn when asked for** ([`draw`], off the session lock), in a terminal of its own of the tab's
//!   size, the cursor starting where the command found it: a progress bar shows its last state, and
//!   a program that places the cursor finds its rows.

use std::collections::VecDeque;

use kaava_ipc::{RemoteCommand, RemoteRow};

use crate::{
    engine::Engine,
    timeline::frame::{Frame, Grid},
    vt::ShellMark,
};

pub const KEEP: usize = 64 * 1024;
pub const KEEP_ALL: usize = 512 * 1024;
pub const MOST: usize = 100;
/// The most rows of one command sent: its last.
pub const ROWS: usize = 200;

#[derive(Debug, Clone)]
pub struct Command {
    n: u64,
    rev: u64,
    line: Option<String>,
    folder: Option<String>,
    at: u64,
    ended: Option<(u64, Option<i32>)>,
    /// The tab's size, and the screen row the command began on.
    size: (u16, u16),
    row: u16,
    out: Vec<u8>,
    /// The start of `out` is gone.
    cut: bool,
}

#[derive(Debug, Default)]
pub struct Commands {
    /// The hook has spoken.
    hooked: bool,
    list: VecDeque<Command>,
    next: u64,
    rev: u64,
    line: Option<String>,
    folder: Option<String>,
}

impl Commands {
    pub fn hooked(&self) -> bool {
        self.hooked
    }
    pub fn rev(&self) -> u64 {
        self.rev
    }
    /// The oldest command still kept.
    pub fn first(&self) -> u64 {
        self.list.front().map_or(self.next, |c| c.n)
    }

    pub fn running(&self) -> bool {
        self.list.back().is_some_and(|c| c.ended.is_none())
    }

    /// The commands that changed after `rev`, at most the last `most`.
    pub fn since(&self, rev: u64, most: usize) -> Vec<Command> {
        self.list.iter().skip(self.list.len().saturating_sub(most)).filter(|c| c.rev > rev).cloned().collect()
    }

    /// Output came (nothing, unless a command runs).
    pub fn output(&mut self, bytes: &[u8]) {
        let Some(c) = self.list.back_mut().filter(|c| c.ended.is_none() && !bytes.is_empty()) else { return };
        self.rev += 1;
        c.rev = self.rev;
        c.out.extend_from_slice(&bytes[bytes.len().saturating_sub(2 * KEEP)..]);
        c.cut |= bytes.len() > 2 * KEEP;
        if c.out.len() > 2 * KEEP {
            c.trim();
        }
    }

    /// The tab has a new size.
    pub fn resized(&mut self, cols: u16, rows: u16) {
        if let Some(c) = self.list.back_mut().filter(|c| c.ended.is_none()) {
            c.size = (cols, rows);
            c.row = c.row.min(rows.saturating_sub(1));
        }
    }

    /// The hook said `mark`; `size` and `row`: the tab's, there.
    pub fn mark(&mut self, mark: ShellMark, now: u64, size: (u16, u16), row: u16) {
        self.hooked = true;
        match mark {
            ShellMark::Line(l) => self.line = Some(l),
            ShellMark::Folder(f) => self.folder = Some(f),
            ShellMark::Run => {
                self.end(now, None);
                self.rev += 1;
                self.list.push_back(Command { n: self.next, rev: self.rev, line: self.line.take(), folder: self.folder.clone(), at: now, ended: None, size, row, out: Vec::new(), cut: false });
                self.next += 1;
                self.tidy();
            }
            ShellMark::Done(code) => self.end(now, code),
            // A prompt with no end before it: the shell is back all the same.
            ShellMark::Prompt => self.end(now, None),
        }
    }

    fn end(&mut self, now: u64, code: Option<i32>) {
        let Some(c) = self.list.back_mut().filter(|c| c.ended.is_none()) else { return };
        // Enter on an empty line: nothing was named, nothing came back.
        if code.is_none() && c.line.is_none() && draw(c.clone()).rows.is_empty() {
            self.list.pop_back();
            self.rev += 1;
            return;
        }
        c.ended = Some((now, code));
        c.trim();
        c.out.shrink_to_fit();
        self.rev += 1;
        c.rev = self.rev;
        self.tidy();
    }

    fn tidy(&mut self) {
        while self.list.len() > MOST || (self.list.len() > 1 && self.list.iter().map(|c| c.out.len()).sum::<usize>() > KEEP_ALL) {
            self.list.pop_front();
        }
    }
}

impl Command {
    /// Keeps the newest [`KEEP`] bytes, from the start of a line where there is one.
    fn trim(&mut self) {
        let Some(over) = self.out.len().checked_sub(KEEP).filter(|n| *n > 0) else { return };
        let at = over + memchr::memchr(b'\n', &self.out[over..]).map_or(0, |i| i + 1);
        self.out.drain(..at);
        self.cut = true;
    }
}

/// What `c` printed, as a terminal shows it: no blank rows around it, its last [`ROWS`].
pub fn draw(c: Command) -> RemoteCommand {
    let (cols, rows) = c.size;
    let mut e = Engine::new(cols, rows);
    let row = if c.cut { rows } else { c.row + 1 };
    e.feed(format!("\x1b[{row};1H").as_bytes());
    e.feed(&c.out);
    e.settle();
    let (grid, wraps) = Grid::copy_with_history(&e, u16::MAX);
    let frame = Frame::build(&grid);
    let screen_program = memchr::memmem::find(&c.out, b"\x1b[?1049h").is_some();
    let lines = if frame.alt { &[][..] } else { &frame.lines[..] };
    let end = lines.iter().rposition(|l| !l.is_empty()).map_or(0, |i| i + 1);
    let start = lines.iter().position(|l| !l.is_empty()).unwrap_or(0).min(end);
    let from = start.max(end.saturating_sub(ROWS));
    let (styles, runs) = crate::peek::styled(lines[from..end].iter());
    let rows: Vec<RemoteRow> = runs.into_iter().enumerate().map(|(i, runs)| RemoteRow { at: i as u64, runs, wrapped: wraps[from + i] && from + i + 1 < end }).collect();
    RemoteCommand {
        n: c.n,
        line: c.line,
        folder: c.folder,
        at: c.at,
        ended: c.ended.map(|(at, _)| at),
        code: c.ended.and_then(|(_, code)| code),
        screen: screen_program && (frame.alt || rows.is_empty()),
        cut: c.cut || from > start,
        cols: grid.cols(),
        styles,
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (u16, u16) = (40, 10);
    fn text(c: &RemoteCommand) -> Vec<String> {
        c.rows.iter().map(|r| r.runs.iter().map(|x| x.3.as_str()).collect::<Vec<_>>().join(" ")).collect()
    }
    fn run(c: &mut Commands, line: &str, out: &[u8], code: Option<i32>) {
        c.mark(ShellMark::Line(line.into()), 1, SIZE, 3);
        c.mark(ShellMark::Run, 1, SIZE, 3);
        c.output(out);
        c.mark(ShellMark::Done(code), 5, SIZE, 3);
    }
    fn all(c: &Commands) -> Vec<RemoteCommand> {
        c.since(0, MOST).into_iter().map(draw).collect()
    }

    #[test]
    fn each_command_has_its_own_output_and_how_it_ended() {
        let mut c = Commands::default();
        assert!(!c.hooked());
        c.mark(ShellMark::Prompt, 0, SIZE, 0);
        assert!(c.hooked() && all(&c).is_empty());
        c.output(b"PS C:\\w> git status");
        c.mark(ShellMark::Folder("C:\\w".into()), 0, SIZE, 0);
        run(&mut c, "git status", b"\r\nclean\r\n\r\n", Some(0));
        c.output(b"PS C:\\w> ");
        run(&mut c, "npm test", b"1 \x1b[31mfailed\x1b[0m\r\n", Some(1));
        let l = all(&c);
        assert_eq!(l.iter().map(|c| (c.n, c.line.as_deref().unwrap(), c.code, text(c))).collect::<Vec<_>>(), [
            (0, "git status", Some(0), vec!["clean".to_string()]),
            (1, "npm test", Some(1), vec!["1 failed".to_string()]),
        ]);
        assert_eq!((l[0].folder.as_deref(), l[0].at, l[0].ended), (Some("C:\\w"), 1, Some(5)));
        assert_eq!(l[1].rows[0].runs.len(), 2, "its colours are kept");
    }

    #[test]
    fn a_name_is_for_one_command_only() {
        let mut c = Commands::default();
        run(&mut c, "git status", b"clean\r\n", Some(0));
        // The hook names nothing here (a password typed at the prompt): it is not the last one's name.
        c.mark(ShellMark::Run, 6, SIZE, 3);
        c.output(b"not recognized\r\n");
        c.mark(ShellMark::Done(Some(1)), 7, SIZE, 3);
        assert_eq!(all(&c)[1].line, None);
    }

    #[test]
    fn a_command_resized_while_it_runs_is_drawn_at_the_new_size() {
        let mut c = Commands::default();
        c.mark(ShellMark::Run, 1, SIZE, 3);
        c.resized(60, 10);
        c.output("x".repeat(50).as_bytes());
        c.mark(ShellMark::Done(Some(0)), 5, (60, 10), 3);
        let d = &all(&c)[0];
        assert_eq!((d.cols, d.rows.len()), (60, 1));
        c.resized(20, 10);
        assert_eq!(all(&c)[0].cols, 60, "one that ended keeps its size");
    }

    #[test]
    fn output_that_was_dropped_is_said_even_when_little_shows() {
        let mut c = Commands::default();
        run(&mut c, "copy", "\r50 %".repeat(KEEP / 4).as_bytes(), Some(0));
        let d = &all(&c)[0];
        assert_eq!((text(d), d.cut), (vec!["50 %".to_string()], true));
    }

    #[test]
    fn an_empty_line_is_no_command_but_an_unnamed_one_that_printed_is() {
        let mut c = Commands::default();
        c.mark(ShellMark::Run, 1, SIZE, 0);
        c.output(b"\r\n");
        c.mark(ShellMark::Done(None), 1, SIZE, 0);
        assert!(all(&c).is_empty());
        c.mark(ShellMark::Run, 1, SIZE, 0);
        c.output(b"not recognized\r\n");
        c.mark(ShellMark::Done(Some(1)), 1, SIZE, 0);
        assert_eq!((all(&c)[0].line.clone(), text(&all(&c)[0])), (None, vec!["not recognized".to_string()]));
    }

    #[test]
    fn a_progress_bar_shows_its_last_state_and_placed_rows_stay_the_commands_own() {
        let mut c = Commands::default();
        // The command began on screen row 3 (1-based 4): it goes back there by its number.
        run(&mut c, "build", b"10%\r50%\r100%\r\nx\x1b[4;1Hdone\x1b[5;1Hy\r\n", Some(0));
        assert_eq!(text(&all(&c)[0]), ["done", "y"]);
    }

    #[test]
    fn only_what_changed_is_told_again() {
        let mut c = Commands::default();
        run(&mut c, "a", b"1\r\n", Some(0));
        let seen = c.rev();
        assert!(c.since(seen, MOST).is_empty());
        c.mark(ShellMark::Run, 2, SIZE, 0);
        c.output(b"half");
        assert!(c.running());
        let new = c.since(seen, MOST);
        assert_eq!(new.iter().map(|c| c.n).collect::<Vec<_>>(), [1]);
        let seen = c.rev();
        c.output(b" done");
        assert_eq!(text(&draw(c.since(seen, MOST).remove(0))), ["half done"]);
        assert_eq!(c.since(0, 1).len(), 1, "the last only");
    }

    #[test]
    fn long_output_keeps_its_end_and_says_so() {
        let mut c = Commands::default();
        c.mark(ShellMark::Run, 1, SIZE, 0);
        for i in 0..60_000 {
            c.output(format!("line {i}\r\n").as_bytes());
        }
        c.mark(ShellMark::Done(Some(0)), 2, SIZE, 0);
        let kept = c.since(0, 1).remove(0);
        assert!(kept.out.len() <= KEEP && kept.out.starts_with(b"line "));
        let d = draw(kept);
        assert!(d.cut);
        assert_eq!((d.rows.len(), text(&d).last().cloned()), (ROWS, Some("line 59999".to_string())));
        for _ in 0..MOST + 5 {
            run(&mut c, "x", &vec![b'a'; KEEP], Some(0));
        }
        assert!(c.list.iter().map(|c| c.out.len()).sum::<usize>() <= KEEP_ALL);
        assert_eq!(c.first(), c.list[0].n);
    }

    #[test]
    fn a_full_screen_program_is_named_as_one_and_a_wrapped_line_is_marked() {
        let mut c = Commands::default();
        c.mark(ShellMark::Run, 1, SIZE, 0);
        c.output(b"\x1b[?1049h\x1b[Hmenu");
        let d = all(&c).remove(0);
        assert!(d.screen && d.rows.is_empty() && d.ended.is_none());
        c.output(b"\x1b[?1049l");
        c.mark(ShellMark::Done(Some(0)), 1, SIZE, 0);
        assert!(all(&c)[0].screen);
        run(&mut c, "long", &[&[b'z'; 50][..], b"\r\nend\r\n"].concat(), Some(0));
        assert_eq!(all(&c)[1].rows.iter().map(|r| r.wrapped).collect::<Vec<_>>(), [true, false, false]);
    }
}
