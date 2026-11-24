//! The differential fuzz at a fixed size (docs/plans/2026-11-23-headless-vt.md, Task 5, G8 and
//! G11): seeded random streams, each fed to the engine at one size, its snapshot drawn into a
//! fresh xterm.js and compared, cell for cell, with an xterm.js fed the stream itself
//! (`apps/desktop/scripts/snapshot-differential.mjs`). Shared by `tests/snapshot_differential.rs`
//! (the committed cases, and the live run) and nothing else.
#![allow(dead_code)]
use std::path::PathBuf;

use kaava_supervisor::engine::{Engine, canonical};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/vt")
}

/// xorshift64: the same sequence on every machine.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // SplitMix64 of the seed, so neighbouring seeds start far apart.
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Self((z ^ (z >> 31)) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len() as u64) as usize]
    }
}

/// Which sequences a stream may hold.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Alphabet {
    /// What the committed cases use: everything but the classes where the engine's own model
    /// is known to differ from xterm.js's and is being fixed in the vendored crates (the pending
    /// list in `snapshot.differential.test.ts`): `CSI n S` / `T`, `?12`, origin mode, LNM,
    /// zero-width characters that join nothing, C1 controls.
    Settled,
    /// Everything, those classes too (the live run).
    All,
}

/// One random stream for a terminal of `cols` x `rows`, about `len` bytes long.
pub fn stream(r: &mut Rng, cols: u16, rows: u16, len: usize, alphabet: Alphabet) -> Vec<u8> {
    const TEXT: &[&str] = &["a", "Z", " ", "  ", "日", "本", "🚀", "─", "é", "©", "e\u{301}", "❤\u{fe0f}", "wrap-me-", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"];
    const SGR: &[&str] = &["0", "1", "2", "3", "4", "4:3", "5", "7", "8", "9", "21", "22", "24", "27", "53", "55", "31", "42", "38;5;200", "48;2;1;2;3", "58;2;9;9;9", "39", "49", "97", "107", "44"];
    const MODES: &[&str] = &["1", "7", "25", "1000", "1002", "1004", "1006", "1049", "2004"];
    const UNSETTLED_TEXT: &[&str] = &["\u{301}", "\u{200d}", "\u{fe0f}", "\u{9c}", "\u{9b}", "\u{85}"];
    const UNSETTLED: &[&str] = &["\x1b[2S", "\x1b[T", "\x1b[?12h", "\x1b[?12l", "\x1b[?6h", "\x1b[?6l", "\x1b[20h", "\x1b[20l", "\x1b[?47h", "\x1b[?1047h", "\x1b[?1005h", "\x1b[!p", "\x1b[?45h"];
    let mut out = Vec::new();
    let (c, l) = (u64::from(cols), u64::from(rows));
    let mut link = false;
    while out.len() < len {
        let s: String = match r.below(24) {
            0..=7 => r.pick(TEXT).to_string(),
            8 => r.pick(&["\r", "\n", "\r\n", "\r\n", "\t", "\x08"]).to_string(),
            9 => format!("\x1b[{};{}H", 1 + r.below(l + 2), 1 + r.below(c + 3)),
            10 => format!("\x1b[{}{}", r.below(c + 2), r.pick(&["A", "B", "C", "D", "G", "d", "E", "F"])),
            11 => format!("\x1b[{}{}", r.pick(&["", "0", "1", "2"]), r.pick(&["K", "J"])),
            12 => format!("\x1b[{}{}", r.below(c.min(8)) + 1, r.pick(&["X", "P", "@", "L", "M", "b"])),
            13 | 14 => {
                let params: Vec<&str> = (0..1 + r.below(3)).map(|_| r.pick(SGR)).collect();
                format!("\x1b[{}m", params.join(";"))
            }
            15 => {
                let (top, bottom) = (1 + r.below(l), 1 + r.below(l));
                if r.below(3) == 0 { "\x1b[r".into() } else { format!("\x1b[{};{}r", top.min(bottom), top.max(bottom)) }
            }
            16 => r.pick(&["\x1b7", "\x1b8", "\x1b[s", "\x1b[u"]).to_string(),
            17 => format!("\x1b[?{}{}", r.pick(MODES), if r.below(2) == 0 { "h" } else { "l" }),
            18 => r.pick(&["\x1b(0", "\x1b(B", "\x1b)0", "\x0e", "\x0f", "\x1b=", "\x1b>", "\x1bH", "\x1b[g", "\x1b[3g", "\x1bD", "\x1bM", "\x1bE"]).to_string(),
            19 => format!("\x1b]2;{}\x07", r.pick(&["title", "t ✓", "", "a;b"])),
            20 => {
                link = !link;
                if link {
                    let id = if r.below(2) == 0 { String::new() } else { format!("id={}", r.below(4)) };
                    format!("\x1b]8;{id};http://e/{}\x1b\\", r.below(5))
                } else {
                    "\x1b]8;;\x1b\\".into()
                }
            }
            21 => format!("\x1b[{} q", r.below(7)),
            22 => "line of text\r\n".repeat(1 + r.below(4) as usize),
            _ if alphabet == Alphabet::All => {
                if r.below(2) == 0 { r.pick(UNSETTLED_TEXT).into() } else { r.pick(UNSETTLED).into() }
            }
            _ => r.pick(TEXT).to_string(),
        };
        out.extend_from_slice(s.as_bytes());
    }
    out
}

/// A case: a size and a stream.
#[derive(Clone, Debug)]
pub struct Case {
    pub name: String,
    pub cols: u16,
    pub rows: u16,
    pub stream: Vec<u8>,
}

/// The seeded case `seed`. One in twelve is wide and long, so lines reach the cold history
/// (hot_lines is 200 at 300 columns).
pub fn seeded(seed: u64, alphabet: Alphabet) -> Case {
    let mut r = Rng::new(seed);
    let (cols, rows, len) = if r.below(12) == 0 {
        (300 + r.below(40) as u16, 1 + r.below(4) as u16, 300 + r.below(600) as usize)
    } else {
        (2 + r.below(39) as u16, 1 + r.below(10) as u16, 40 + r.below(900) as usize)
    };
    let mut stream = stream(&mut r, cols, rows, len, alphabet);
    if cols >= 300 {
        // Enough lines to fill the hot history and spill.
        for n in 0..215 + r.below(40) {
            stream.extend_from_slice(format!("\x1b[3{}m{n}\x1b[0m\t{}\r\n", n % 8, "w".repeat(r.below(30) as usize)).as_bytes());
        }
        stream.extend(self::stream(&mut r, cols, rows, 200, alphabet));
    }
    Case { name: format!("seed-{seed}"), cols, rows, stream }
}

/// The engine fed a case in 4 KiB chunks, as a session feeds it (`Engine::feed_deferred`: plain
/// lines held, the oldest of a long run dropped), then settled.
pub fn engine(case: &Case) -> Engine {
    let mut e = Engine::new(case.cols, case.rows);
    for chunk in case.stream.chunks(4096) {
        e.feed_deferred(chunk);
    }
    e.settle();
    e
}

pub fn snapshot(e: &Engine) -> Vec<u8> {
    let mut out = Vec::new();
    e.snapshot(&mut out);
    out
}

pub fn hash(cells: &str) -> String {
    Sha256::digest(cells.as_bytes())[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// A dump's lines as `<isWrapped>:<hash of the cells>`, and its other lines (the state).
pub fn digest(dump: &str) -> (Vec<String>, Vec<String>) {
    let (mut lines, mut state) = (Vec::new(), Vec::new());
    for l in dump.lines() {
        match l.strip_prefix("line ") {
            Some(rest) => lines.push(format!("{}:{}", &rest[..1], hash(&rest[2..]))),
            None => state.push(l.to_string()),
        }
    }
    (lines, state)
}

/// What is committed for a case: the stream, the engine's snapshot, and its own grid (digested).
pub fn record(case: &Case) -> Value {
    let e = engine(case);
    let (lines, state) = digest(&canonical::dump(&e));
    json!({
        "name": case.name,
        "cols": case.cols,
        "rows": case.rows,
        "stream": encode64(&case.stream),
        "snap": encode64(&snapshot(&e)),
        "lines": lines,
        "state": state,
        "cold": !e.cold().is_empty(),
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode64(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for chunk in b.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &x)| n | u32::from(x) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

pub fn decode64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|&c| c != b'=') {
        acc = acc << 6 | B64.iter().position(|&b| b == c).expect("base64") as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}
