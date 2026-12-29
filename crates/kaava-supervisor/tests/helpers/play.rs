//! Turns a stand-in agent plays by itself (`fake_claude.rs`, `fake_codex.rs`), so a window check can have
//! two of them talk as the real ones do. Sidecar `<exe>.turns` names a JSON file, read again at each
//! prompt: `[{"when": "<words in the prompt>", "do": [<step>…]}]`. The first turn not played yet whose
//! words are in the prompt is played, each once; with none, the prompt is a prompt as ever. A step is one
//! of `{"wait": ms}`, `{"said": text}`, `{"read": path}`, `{"ran": command, "out": text, "failed": bool}`,
//! `{"edit": path, "text": whole new text}` (the file is really written), `{"ask": [line…]}` (the lines
//! drawn as a question; an arrow moves its mark, any other key answers it), `{"stay": true}` (the turn does not end).
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
};

use serde_json::Value;

/// The turns file of the stand-in at `exe`, and which of its turns were played.
pub struct Turns {
    file: PathBuf,
    played: HashSet<usize>,
}

impl Turns {
    /// `None` without the sidecar.
    pub fn of(exe: &Path) -> Option<Self> {
        let file = std::fs::read_to_string(format!("{}.turns", exe.display())).ok()?;
        Some(Self { file: PathBuf::from(file.trim()), played: HashSet::new() })
    }

    pub fn next(&mut self, prompt: &str) -> Option<Vec<Value>> {
        let all: Vec<Value> = serde_json::from_slice(&std::fs::read(&self.file).ok()?).ok()?;
        let (i, turn) = all.iter().enumerate().find(|(i, t)| !self.played.contains(i) && t["when"].as_str().is_some_and(|w| prompt.contains(w)))?;
        self.played.insert(i);
        turn["do"].as_array().cloned()
    }
}

/// A question drawn: the screen cleared, then its lines, the cursor hidden.
pub fn draw(lines: &Value) {
    print!("\x1b[2J\x1b[H");
    for l in lines.as_array().into_iter().flatten().filter_map(Value::as_str) {
        print!("{l}\r\n");
    }
    print!("\x1b[?25l");
    std::io::stdout().flush().unwrap();
}

/// The question answered: with numbered choices, one of them marked `\u{276f}`, an arrow draws the mark
/// elsewhere and Enter takes it, as in the real ones. Returns the key, and the choice it took.
pub fn answer(lines: &Value, keys: &mut dyn Iterator<Item = String>) -> String {
    let mut lines: Vec<String> = lines.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    loop {
        let key = keys.next().unwrap_or_default();
        let Some(at) = lines.iter().position(|l| l.contains('\u{276f}')) else { return key };
        if key != ESC_KEY {
            return format!("{key:?} at {}", lines[at].trim());
        }
        let to = match (keys.next().as_deref(), keys.next().as_deref()) {
            (Some("[" | "O"), Some("A")) => at.checked_sub(1),
            (Some("[" | "O"), Some("B")) => Some(at + 1),
            _ => None,
        };
        let numbered = |l: &String| l.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit());
        if let Some(to) = to.filter(|t| lines.get(*t).is_some_and(numbered)) {
            lines[at] = lines[at].replace('\u{276f}', " ");
            let old = lines[to].clone();
            let pad = old.len() - old.trim_start().len();
            lines[to] = format!("{}\u{276f} {}", " ".repeat(pad.saturating_sub(2)), old.trim_start());
        }
        draw(&Value::from(lines.clone()));
    }
}

/// The lines of `path` as they turn into `text`, `-`, `+` and ` `, with two lines around them; and the
/// file written.
pub fn edit(path: &Path, text: &str) -> Vec<String> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), text.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let near = |l: &[&str]| l.iter().map(|l| format!(" {l}")).collect::<Vec<_>>();
    let mut out = near(&a[head.saturating_sub(2)..head]);
    out.extend(a[head..a.len() - tail].iter().map(|l| format!("-{l}")));
    out.extend(b[head..b.len() - tail].iter().map(|l| format!("+{l}")));
    out.extend(near(&a[a.len() - tail..(a.len() - tail + 2).min(a.len())]));
    out
}

pub const PASTE_START: &[u8] = b"\x1b[200~";
pub const PASTE_END: &[u8] = b"\x1b[201~";
/// How long a picture's path takes to become a picture.
pub const ATTACH: std::time::Duration = std::time::Duration::from_millis(300);
/// The line a lone Esc key makes (a typed line is never exactly this: an ESC alone never joins one).
pub const ESC_KEY: &str = "\u{1b}";

/// The lines typed (or pasted) into it, each read printed in hex first with `hex` (`fake-claude in …`). A
/// CR or LF inside a paste is part of the line, as in Claude Code's prompt. While `asking`, each key typed
/// is a line of its own. A paste that is only a `.jpg` file's path is attached as the real ones do it:
/// `[Image #1]`, [`ATTACH`] later and before the line's words; Enter before that, and it is lost.
pub fn input_lines(hex: bool, asking: Arc<AtomicBool>) -> impl Iterator<Item = String> {
    let mut stdin = std::io::stdin();
    let (mut line, mut pending) = (Vec::<u8>::new(), Vec::<u8>::new());
    let mut pasting = false;
    let (mut from, attached) = (0, Arc::new(std::sync::Mutex::new((0u32, String::new()))));
    let mut ready = std::collections::VecDeque::<String>::new();
    let mut buf = [0u8; 4096];
    std::iter::from_fn(move || {
        loop {
            if let Some(l) = ready.pop_front() {
                return Some(l);
            }
            let n = match stdin.read(&mut buf) {
                Ok(0) | Err(_) => return None,
                Ok(n) => n,
            };
            if hex {
                let mut out = std::io::stdout();
                for row in buf[..n].chunks(32) {
                    let hex: String = row.iter().map(|b| format!("{b:02x}")).collect();
                    let _ = writeln!(out, "fake-claude in {hex}");
                }
                let _ = out.flush();
            }
            // A bracket may be split between reads: what could still become one waits.
            pending.extend_from_slice(&buf[..n]);
            let mut i = 0;
            while i < pending.len() {
                let rest = &pending[i..];
                let marker = if pasting { PASTE_END } else { PASTE_START };
                if rest.starts_with(marker) {
                    pasting = !pasting;
                    i += marker.len();
                    if pasting {
                        from = line.len();
                    } else if let Ok(path) = std::str::from_utf8(&line[from..])
                        && path.ends_with(".jpg")
                        && Path::new(path).is_file()
                    {
                        line.truncate(from);
                        let (attached, prompt) = (Arc::clone(&attached), attached.lock().unwrap().0);
                        std::thread::spawn(move || {
                            std::thread::sleep(ATTACH);
                            let mut a = attached.lock().unwrap();
                            if a.0 == prompt {
                                let one = format!("[Image #{}] ", a.1.matches('#').count() + 1);
                                a.1.push_str(&one);
                                print!("{one}");
                                let _ = std::io::stdout().flush();
                            }
                        });
                    }
                    continue;
                }
                // A lone ESC that ends a read, outside a paste, is the Esc key (a terminal sends
                // each key's bytes in one piece): its own line, the prompt's line kept.
                if !pasting && rest == [0x1b] {
                    ready.push_back(ESC_KEY.to_owned());
                    i += 1;
                    continue;
                }
                if rest[0] == 0x1b && marker.starts_with(rest) {
                    break; // the start of a bracket: wait for the rest
                }
                match rest[0] {
                    b if asking.load(SeqCst) && !pasting => ready.push_back(char::from(b).to_string()),
                    b'\r' | b'\n' if !pasting => {
                        let words = String::from_utf8_lossy(&std::mem::take(&mut line)).into_owned();
                        let mut a = attached.lock().unwrap();
                        let pictures = std::mem::take(&mut a.1);
                        a.0 += 1;
                        ready.push_back(if pictures.is_empty() { words } else { format!("{pictures}{}", words.trim_start()) });
                    }
                    b'\r' => line.push(b'\n'),
                    b => line.push(b),
                }
                i += 1;
            }
            pending.drain(..i);
        }
    })
}

/// Its console input as Claude Code's is: raw (no line editing, no echo, Ctrl+C a byte) and in VT
/// mode, so a paste's brackets and the terminal's key sequences arrive as they were sent. Nothing
/// changes when its input is not a console (a pipe, in `fake_claude_spy.rs`).
pub fn raw_console_input() {
    use windows_sys::Win32::System::Console::{
        ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleMode, GetStdHandle,
        STD_INPUT_HANDLE, SetConsoleMode,
    };
    // SAFETY: plain console calls on this process's own standard input.
    unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE);
        let mut mode = 0;
        if GetConsoleMode(input, &mut mode) != 0 {
            mode &= !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT);
            SetConsoleMode(input, mode | ENABLE_VIRTUAL_TERMINAL_INPUT);
        }
    }
}
