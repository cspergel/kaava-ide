//! Reflow scenarios (`apps/desktop/scripts/reflow-scenarios.mjs`) replayed into the engine and
//! compared with a reference xterm.js, for `tests/reflow_fixtures.rs` (committed expectations) and
//! `tests/reflow_fuzz.rs` (a live reference). The comparison is bottom-aligned over the engine's own
//! lines (its hot history and screen: the cold history is text, checked through a snapshot), and
//! covers every line's cells and `isWrapped`, the line count while nothing went cold, and the rest
//! of the state (cursor, saved cursor, region, modes, buffer, title).
#![allow(dead_code)]
use std::path::{Path, PathBuf};

use kaava_supervisor::engine::{Engine, canonical};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// As `KEPT_LINES` in reflow-scenarios.mjs: the newest lines an expectation keeps, plus the screen.
pub const KEPT_LINES: usize = 2_048;

pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

#[derive(Clone, Debug)]
pub enum Step {
    Write(Vec<u8>),
    Resize(u16, u16),
}

impl Step {
    pub fn describe(&self) -> String {
        match self {
            Step::Write(b) if b.len() <= 120 => format!("write {:?}", String::from_utf8_lossy(b)),
            Step::Write(b) => format!("write ({} bytes)", b.len()),
            Step::Resize(c, r) => format!("resize {c}x{r}"),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            Step::Write(b) => json!({ "write": encode64(b) }),
            Step::Resize(c, r) => json!({ "resize": [c, r] }),
        }
    }
}

/// The reference's state after one step: line hashes and flags for the newest lines.
#[derive(Clone, Debug, PartialEq)]
pub struct Expect {
    pub total: usize,
    pub wrapped: Vec<u8>,
    pub lines: Vec<String>,
    pub state: Vec<String>,
    /// The lines' text, when the expectation came from a live dump (for messages).
    pub text: Option<Vec<String>>,
}

pub struct Scenario {
    pub name: String,
    pub cols: u16,
    pub rows: u16,
    pub steps: Vec<Step>,
    pub expect: Vec<Expect>,
    /// A step where the engine is known to differ from the reference (the scenario's `known`,
    /// with why): it must differ there, and later steps are not compared.
    pub known: Option<(usize, String)>,
}

pub fn hash(cells: &str) -> String {
    let digest = Sha256::digest(cells.as_bytes());
    digest[..4].iter().map(|b| format!("{b:02x}")).collect()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn decode64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|&c| c != b'=') {
        let v = B64.iter().position(|&b| b == c).unwrap_or_else(|| panic!("not base64: {c}")) as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

pub fn encode64(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for chunk in b.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A dump's lines as (`isWrapped`, cell text), and the rest of the state.
pub fn split(dump: &str) -> (Vec<(u8, &str)>, Vec<&str>) {
    let mut lines = Vec::new();
    let mut state = Vec::new();
    for l in dump.trim_end().split('\n') {
        match l.strip_prefix("line ") {
            Some(rest) => lines.push((rest.as_bytes()[0], &rest[2..])),
            None => state.push(l),
        }
    }
    (lines, state)
}

impl Expect {
    pub fn from_json(v: &Value) -> Self {
        let s = |k: &str| v[k].as_str().unwrap_or_else(|| panic!("expectation has no {k}"));
        Self {
            total: v["total"].as_u64().expect("total") as usize,
            wrapped: s("wrapped").bytes().collect(),
            lines: s("lines").split(' ').filter(|h| !h.is_empty()).map(str::to_string).collect(),
            state: v["state"].as_array().expect("state").iter().map(|l| l.as_str().unwrap().to_string()).collect(),
            text: None,
        }
    }

    /// From a whole reference dump, keeping every line's text.
    pub fn from_dump(dump: &str) -> Self {
        let (lines, state) = split(dump);
        Self {
            total: lines.len(),
            wrapped: lines.iter().map(|l| l.0).collect(),
            lines: lines.iter().map(|l| hash(l.1)).collect(),
            state: state.iter().map(|s| s.to_string()).collect(),
            text: Some(lines.iter().map(|l| l.1.to_string()).collect()),
        }
    }
}

impl Scenario {
    pub fn load(path: &Path) -> Self {
        let v: Value = serde_json::from_slice(&std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).unwrap();
        let steps = v["steps"]
            .as_array()
            .expect("steps")
            .iter()
            .map(|s| {
                if let Some(r) = s["resize"].as_array() {
                    Step::Resize(r[0].as_u64().unwrap() as u16, r[1].as_u64().unwrap() as u16)
                } else if let Some(f) = s["file"].as_str() {
                    Step::Write(std::fs::read(fixtures().join(f)).unwrap_or_else(|e| panic!("{f}: {e}")))
                } else {
                    Step::Write(decode64(s["write"].as_str().expect("a write, a file or a resize")))
                }
            })
            .collect();
        let expect = v["expect"].as_array().map(|e| e.iter().map(Expect::from_json).collect()).unwrap_or_default();
        let known = v["known"].as_object().map(|k| (k["step"].as_u64().unwrap() as usize, k["why"].as_str().unwrap_or("").to_string()));
        Self {
            name: v["name"].as_str().unwrap_or("?").to_string(),
            cols: v["cols"].as_u64().unwrap() as u16,
            rows: v["rows"].as_u64().unwrap() as u16,
            steps,
            expect,
            known,
        }
    }

    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "cols": self.cols, "rows": self.rows, "steps": self.steps.iter().map(Step::to_json).collect::<Vec<_>>() })
    }
}

pub fn apply(e: &mut Engine, step: &Step) {
    match step {
        // As the reference is given it: a recorded stream in 4 KiB chunks (`feed` in
        // xterm-dump.mjs), a scenario's write whole. (xterm.js ends a print run where its input
        // does, and so does `Engine::feed`.)
        Step::Write(b) if b.len() > 64 * 1024 => b.chunks(4096).for_each(|c| e.feed(c)),
        Step::Write(b) => e.feed(b),
        Step::Resize(c, r) => e.resize(*c, *r),
    }
}

/// Every difference between the engine's state and `want`, bottom-aligned over the engine's lines
/// (empty: equal). The first differing line is shown both ways when the reference's text is known.
pub fn compare(e: &Engine, want: &Expect) -> Vec<String> {
    let dump = canonical::dump(e);
    let (lines, state) = split(&dump);
    let mut found = Vec::new();
    // While nothing went cold, the engine holds every line the reference does.
    if e.cold().is_empty() && lines.len() != want.total {
        found.push(format!("{} lines here, {} in the reference", lines.len(), want.total));
    }
    if lines.len() > want.total {
        found.push(format!("{} lines here, more than the reference's {}", lines.len(), want.total));
    }
    if lines.len() > want.lines.len() && want.lines.len() < want.total {
        found.push(format!("{} lines here, more than the {} the expectation kept", lines.len(), want.lines.len()));
    }
    let mut shown = false;
    let mut differing = 0;
    for k in 1..=lines.len().min(want.lines.len()) {
        let (wrapped, cells) = lines[lines.len() - k];
        let at = want.lines.len() - k;
        let same_cells = hash(cells) == want.lines[at];
        if same_cells && wrapped == want.wrapped[at] {
            continue;
        }
        differing += 1;
        if shown {
            continue;
        }
        shown = true;
        if same_cells {
            found.push(format!("line -{k}: isWrapped {} in the reference, {} here", want.wrapped[at] as char, wrapped as char));
        } else {
            let reference = match &want.text {
                Some(t) => format!("{} {}", want.wrapped[at] as char, t[at]),
                None => format!("{} <cells hashed {}>", want.wrapped[at] as char, want.lines[at]),
            };
            found.push(format!("line -{k} differs:\n    reference: {reference}\n    engine:    {} {cells}", wrapped as char));
        }
    }
    if differing > 1 {
        found.push(format!("{differing} lines differ in all"));
    }
    for i in 0..state.len().max(want.state.len()) {
        let (a, b) = (want.state.get(i).map(String::as_str), state.get(i).copied());
        if a != b {
            found.push(format!("state differs:\n    reference: {}\n    engine:    {}", a.unwrap_or("-"), b.unwrap_or("-")));
        }
    }
    found
}

/// Replays `s` into a fresh engine and compares after every step; the first failing step, if any,
/// as (step index, differences).
pub fn check(s: &Scenario) -> Result<Engine, (usize, Vec<String>)> {
    assert_eq!(s.steps.len(), s.expect.len(), "{}: one expectation per step", s.name);
    let mut e = Engine::new(s.cols, s.rows);
    for (i, (step, want)) in s.steps.iter().zip(&s.expect).enumerate() {
        apply(&mut e, step);
        let found = compare(&e, want);
        if let Some((known, why)) = &s.known
            && i == *known
        {
            if found.is_empty() {
                return Err((i, vec![format!("the known difference ({why}) went away: update the scenario")]));
            }
            return Ok(e);
        }
        if !found.is_empty() {
            // For a closer look: the engine's whole dump at the failing step.
            if let Some(at) = std::env::var_os("KAAVA_REFLOW_DUMP") {
                let _ = std::fs::write(at, canonical::dump(&e));
            }
            return Err((i, found));
        }
    }
    Ok(e)
}

pub fn report(s: &Scenario, step: usize, found: &[String]) -> String {
    let around: Vec<String> = s.steps.iter().enumerate().take(step + 1).skip(step.saturating_sub(2)).map(|(i, st)| format!("  {i}: {}", st.describe())).collect();
    format!("{} (step {step}, after\n{}):\n  {}", s.name, around.join("\n"), found.join("\n  "))
}
