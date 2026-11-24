//! Test helper (the glyph-width probe, `tests/glyph_width.rs`): prints each of [`CASES`] at the
//! start of a cleared line, the way a console program does (`WriteConsoleW`, VT processing on), and
//! asks the console host where that left the cursor (`GetConsoleScreenBufferInfo`). That is the
//! column the host believes in, and so the one it uses for what it computes itself (a program's
//! cursor queries and moves through the console API, PSReadLine's redraws). Prints
//! `width <case> <column>` for each, then `width-done`.
use windows_sys::Win32::System::Console::{
    CONSOLE_SCREEN_BUFFER_INFO, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
    GetConsoleScreenBufferInfo, GetStdHandle, STD_OUTPUT_HANDLE, SetConsoleMode, WriteConsoleW,
};

/// The probe's text, also read by `tests/glyph_width.rs` (and the research's xterm.js check).
pub const CASES: [(&str, &str); 22] = [
    ("ASCII", "ab"),
    ("CJK", "\u{4E2D}\u{6587}"),
    ("ambiguous U+00A7", "\u{A7}"),
    ("e + U+0301", "e\u{301}"),
    ("a + two combining marks", "a\u{301}\u{302}"),
    ("precomposed e-acute", "\u{E9}"),
    ("VS16 heart", "\u{2764}\u{FE0F}"),
    ("VS16 smiley", "\u{263A}\u{FE0F}"),
    ("VS15 watch", "\u{231A}\u{FE0E}"),
    ("wide emoji watch", "\u{231A}"),
    ("emoji", "\u{1F600}"),
    ("thumbs up + skin tone", "\u{1F44D}\u{1F3FD}"),
    ("ZWJ family", "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}"),
    ("ZWJ rainbow flag", "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}"),
    ("flag FI", "\u{1F1EB}\u{1F1EE}"),
    ("keycap 1", "1\u{FE0F}\u{20E3}"),
    ("Devanagari conjunct", "\u{915}\u{94D}\u{937}\u{93F}"),
    ("Hangul jamo L V T", "\u{1100}\u{1161}\u{11A8}"),
    ("zero-width space", "x\u{200B}y"),
    ("halfwidth katakana", "\u{FF71}"),
    ("fullwidth A", "\u{FF21}"),
    ("text after a family", "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}ab"),
];

fn write(out: windows_sys::Win32::Foundation::HANDLE, s: &str) {
    let wide: Vec<u16> = s.encode_utf16().collect();
    let mut done = 0u32;
    // SAFETY: a console output handle and a buffer that outlives the call.
    unsafe { WriteConsoleW(out, wide.as_ptr().cast(), wide.len() as u32, &mut done, std::ptr::null()) };
}

fn main() {
    // SAFETY: plain console calls on this process's own standard output.
    let out = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    unsafe {
        let mut mode = 0;
        GetConsoleMode(out, &mut mode);
        SetConsoleMode(out, mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
    }
    let mut found = Vec::new();
    for (_, text) in CASES {
        write(out, &format!("\r\x1b[2K{text}"));
        // SAFETY: as above; `info` is an out parameter.
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetConsoleScreenBufferInfo(out, &mut info) } != 0;
        found.push(if ok { i32::from(info.dwCursorPosition.X) } else { -1 });
        write(out, "\r\n");
    }
    for (i, x) in found.iter().enumerate() {
        write(out, &format!("width {i} {x}\r\n"));
    }
    write(out, "width-done\r\n");
}
