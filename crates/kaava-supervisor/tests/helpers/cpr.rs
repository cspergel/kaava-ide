//! Test helper (`tests/server_e2e.rs`, and hands-on check 32 of
//! docs/plans/2026-11-23-headless-vt.md): asks the terminal where its cursor is (CPR, `ESC [ 6 n`)
//! every `--every-ms` (default 2 000), and prints how long each reply took and what it was:
//! `cpr 3 ms 5;12` (or `cpr timeout` after 5 s). Its console input is in VT mode, so the reply
//! arrives as the terminal sent it. `--count N` stops after N queries (default: until killed).
//! `--prefix TEXT` prints TEXT before the first query, so the reply has a column to tell.
use std::{
    io::{Read, Write},
    sync::mpsc,
    time::{Duration, Instant},
};

use windows_sys::Win32::System::Console::{
    ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleMode, GetStdHandle,
    STD_INPUT_HANDLE, SetConsoleMode,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut every, mut count, mut prefix) = (2_000u64, u64::MAX, String::new());
    while let Some(a) = args.next() {
        if a == "--prefix" {
            prefix = args.next().expect("text after --prefix");
            continue;
        }
        let v = args.next().and_then(|v| v.parse().ok()).expect("a number after each flag");
        match a.as_str() {
            "--every-ms" => every = v,
            "--count" => count = v,
            other => panic!("unknown flag {other}"),
        }
    }
    // SAFETY: plain console calls on this process's own standard input.
    let (input, saved) = unsafe {
        let input = GetStdHandle(STD_INPUT_HANDLE);
        let mut mode = 0;
        GetConsoleMode(input, &mut mode);
        let saved = mode;
        mode &= !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT);
        SetConsoleMode(input, mode | ENABLE_VIRTUAL_TERMINAL_INPUT);
        (input as usize, saved)
    };
    // Input is read on a thread of its own, so a missing reply times out.
    let (tx, rx) = mpsc::channel::<u8>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut b = [0u8; 1];
        while stdin.read(&mut b).is_ok_and(|n| n == 1) {
            // Processed input is off (the reply must arrive as bytes), so Ctrl+C is a byte here,
            // not a signal: quit on it, with the console's mode as it was.
            if b[0] == 0x03 {
                // SAFETY: the same handle, restored to the mode read above.
                unsafe { SetConsoleMode(input as _, saved) };
                std::process::exit(130);
            }
            if tx.send(b[0]).is_err() {
                break;
            }
        }
    });
    let mut out = std::io::stdout();
    let _ = write!(out, "{prefix}");
    for _ in 0..count {
        let asked = Instant::now();
        let _ = write!(out, "\x1b[6n");
        let _ = out.flush();
        let mut reply = Vec::new();
        let line = loop {
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(b) => {
                    reply.push(b);
                    if b == b'R' {
                        let text = String::from_utf8_lossy(&reply);
                        let at = text.rfind('[').map_or("?", |i| &text[i + 1..text.len() - 1]).to_string();
                        break format!("cpr {} ms {at}", asked.elapsed().as_millis());
                    }
                }
                Err(_) => break "cpr timeout".to_string(),
            }
        };
        let _ = write!(out, "{line}\r\n");
        let _ = out.flush();
        std::thread::sleep(Duration::from_millis(every));
    }
}
