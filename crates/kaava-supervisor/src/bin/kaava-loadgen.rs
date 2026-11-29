//! Synthetic terminal load for benchmarks (Task 12).
//!
//! ```text
//! kaava-loadgen claude-like [secs] [--seed N]  spinner/status redraw at 12 Hz plus a line every ~0.5 s
//!                                              (roughly an active Claude Code session)
//! kaava-loadgen claude-signals [secs] [--seed N]  claude-like, plus what Claude Code 2.1.330 tells
//!                                              the terminal while it works (the research of
//!                                              docs/plans/2026-11-24-kaava-look.md Task 3): each
//!                                              frame drawn with the cursor hidden, and a spinner
//!                                              title (OSC 0, `◐`/`◑`) about once a second
//! kaava-loadgen claude-storm [secs] [--seed N]  a status storm (the plan's gate K5): claude-like
//!                                              frames every 100 ms, each changing Claude Code's
//!                                              state in turn (working: a spinner title; idle: the
//!                                              `✳` title; needs you: the `✳` title with the cursor
//!                                              left hidden): 10 changes a second
//! kaava-loadgen claude-storm-held [secs] [--seed N]  the same storm with each state held for 4
//!                                              claude-like frames (332 ms), past the supervisor's
//!                                              300 ms settle: about 3 changes a second that reach
//!                                              the UI
//! kaava-loadgen claude-transcripts [secs] [--seed N]  claude-signals on the terminal, and on disk what a
//!                                              working Claude Code writes (the Spy plan's gate A1): its
//!                                              pid file, then in its transcript a tool call every 2 s
//!                                              (each answered 1 s later) and a 300 KB api-request-blob
//!                                              line every 10 s, two background subagents with a tool
//!                                              call every 2 s each, and the plugin's noise (a new
//!                                              agent-<hex>.jsonl in the same project folder every second).
//!                                              Claude's folder is named by a sidecar <exe>.claude-dir.
//!                                              Each stand-in edits files of its own (made-up paths under
//!                                              C:\work\s<seed>, never written): no two collide
//!   [--collide N]                              the radar's load (its plan's Task 0, gate X1): the edits
//!                                              are real, in the session's folder (a git worktree), and the
//!                                              first N stand-ins to start (by a slot each claims in Claude's
//!                                              folder) edit one shared pool of 50 files, src\file_<k>.ts; the
//!                                              others files of their own, own\s<slot>\file_<k>.ts. The first
//!                                              also runs R2's build storm in its folder (400 files a second
//!                                              under target\ and node_modules\)
//!   [--usage]                                  the forecaster's load (gate U1): a usage record on every
//!                                              assistant line, 5 in each noise file, and the first two
//!                                              stand-ins each write an "other terminal" transcript (a
//!                                              conversation no tab is linked to) with a usage line every 2 s
//!   [--turn-every S]                           the review load (gate V1): a turn ends every S seconds (S ≥ 6):
//!                                              its last 3 s idle (the `✳` title, the cursor shown, the pid
//!                                              file `idle`, an end_turn record), then a prompt and work again
//!   [--idle-after S]                           the idle loads (gates X2, C13; V6's fixture): works S seconds
//!                                              (with --collide, after its first pass), then ends its turn
//!                                              (the `✳` title, the cursor shown, the pid file `idle`, an
//!                                              end_turn record) and stays at its prompt: nothing more on the
//!                                              terminal or on disk. No subagents and no build storm, so
//!                                              nothing of it changes while it waits
//!   [--prefill-mib N]                          V6's fixture: before its first call, its transcript is filled
//!                                              to N MiB (tool calls and their answers, each Edit naming one
//!                                              of 200 files, src\d<0|1>\f<k>.rs under its folder, the
//!                                              files review_load.py leaves dirty; nothing is written to them)
//!   [--subagents N]                            Smart mode's SM1: N background subagents (1 to 64; 2 without
//!                                              it), one call a second among them in turn, so the transcripts'
//!                                              write rate is the same whatever N: only the spawns differ
//!                                              A copy started bare (below) takes these from a sidecar
//!                                              <exe>.args
//! kaava-loadgen light [secs] [--seed N]        status redraw once a second plus a line every 10 s
//!                                              (an agent that is waiting or thinking)
//! kaava-loadgen flood [secs] [--seed N]        coloured log lines as fast as the console accepts
//!   [--kibps N [--burst-kib N]]                (a test runner); with --kibps, paced at N KiB/s
//!                                              after the first --burst-kib KiB (a busy tab)
//! any mode: --frames N                         stop after N frames (a flood: N lines; to fill a
//!                                              session's history before a benchmark)
//! ```
//!
//! A copy named after a mode (`claude-signals.exe`) started with no arguments runs that mode until
//! killed: a stand-in for a program the supervisor starts bare (`KAAVA_CLAUDE_PATH`).
//!
//! The bytes are a pure function of the mode, the seed and the frame number: two runs with the
//! same seed write the same stream (only the pacing depends on the clock), so runs are comparable.
//! Without `secs` it runs until killed.
use std::{
    io::Write,
    time::{Duration, Instant},
};

/// SplitMix64 (Steele, Lea, Flood 2014): tiny, fast, and fully determined by its seed.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    ClaudeLike,
    ClaudeSignals,
    ClaudeStorm,
    ClaudeStormHeld,
    ClaudeTranscripts,
    Light,
    Flood,
}

impl Mode {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "claude-like" => Some(Self::ClaudeLike),
            "claude-signals" => Some(Self::ClaudeSignals),
            "claude-storm" => Some(Self::ClaudeStorm),
            "claude-storm-held" => Some(Self::ClaudeStormHeld),
            "claude-transcripts" => Some(Self::ClaudeTranscripts),
            "light" => Some(Self::Light),
            "flood" => Some(Self::Flood),
            _ => None,
        }
    }

    /// Time between frames; `None`: as fast as the console accepts.
    fn period(self) -> Option<Duration> {
        match self {
            Self::ClaudeLike | Self::ClaudeSignals | Self::ClaudeStormHeld | Self::ClaudeTranscripts => Some(Duration::from_millis(83)),
            Self::ClaudeStorm => Some(Duration::from_millis(100)),
            Self::Light => Some(Duration::from_millis(1000)),
            Self::Flood => None,
        }
    }

    /// A storm changes Claude Code's state every this many frames.
    fn storm_every(self) -> Option<u64> {
        match self {
            Self::ClaudeStorm => Some(1),
            Self::ClaudeStormHeld => Some(4),
            _ => None,
        }
    }

    /// A status-mode session prints a finished line every this many frames.
    fn line_every(self) -> u64 {
        match self {
            Self::ClaudeLike | Self::ClaudeSignals | Self::ClaudeStorm | Self::ClaudeStormHeld | Self::ClaudeTranscripts => 6,
            Self::Light | Self::Flood => 10,
        }
    }
}

const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
const VERBS: [&str; 4] = ["Reading", "Editing", "Searching", "Writing"];
const DIRS: [&str; 6] = ["components", "server", "lib", "routes", "hooks", "utils"];

/// The frames of a second, near enough (83 ms each): a turn's length in frames is its seconds times this.
const FRAMES_A_SECOND: u64 = 12;
/// A turn's idle end, in seconds.
const TURN_IDLE_SECS: u64 = 3;

/// Where frame `i` is in its turn (`--turn-every`, in frames): `None` while working, `Some(true)`
/// at the first idle frame, `Some(false)` at the other idle ones.
fn turn_idle(i: u64, turn_frames: Option<u64>) -> Option<bool> {
    let t = turn_frames?;
    let idle_from = t - TURN_IDLE_SECS * FRAMES_A_SECOND;
    let at = i % t;
    (at >= idle_from).then_some(at == idle_from)
}

/// Produces the stream one frame at a time.
struct Gen {
    mode: Mode,
    rng: SplitMix64,
    frame: u64,
    tokens: u64,
    /// `--turn-every`, in frames.
    turn_frames: Option<u64>,
    /// `--idle-after`, in frames: the frame that ends the one turn.
    idle_from: Option<u64>,
}

impl Gen {
    fn new(mode: Mode, seed: u64) -> Self {
        Self { mode, rng: SplitMix64(seed), frame: 0, tokens: 0, turn_frames: None, idle_from: None }
    }

    /// With a turn ending every `secs` seconds (claude-transcripts' `--turn-every`).
    fn with_turns(mut self, secs: Option<u64>) -> Self {
        self.turn_frames = secs.map(|s| s * FRAMES_A_SECOND);
        self
    }

    /// With its one turn ending at `secs` seconds (claude-transcripts' `--idle-after`).
    fn with_idle_after(mut self, secs: Option<u64>) -> Self {
        self.idle_from = secs.map(|s| s * FRAMES_A_SECOND);
        self
    }

    /// Past the end of its one turn (`--idle-after`): it draws nothing more.
    fn parked(&self) -> bool {
        self.idle_from.is_some_and(|f| self.frame > f)
    }

    /// Appends the next frame's bytes to `buf`.
    fn next_frame(&mut self, buf: &mut Vec<u8>) {
        let i = self.frame;
        self.frame += 1;
        if let Some(f) = self.idle_from
            && i >= f
        {
            if i == f {
                let _ = write!(buf, "\x1b]0;✳ Working on the load\x07\r\x1b[2K\x1b[38;2;152;195;121m●\x1b[0m Done.\r\n\x1b[?25h");
            }
            return;
        }
        // A turn's idle end: Claude Code's idle title and the cursor shown, once; then nothing until
        // the next turn's first frame (a multiple of 12: its spinner title comes with it).
        match turn_idle(i, self.turn_frames) {
            Some(true) => {
                let _ = write!(buf, "\x1b]0;✳ Working on the load\x07\r\x1b[2K\x1b[38;2;152;195;121m●\x1b[0m Done.\r\n\x1b[?25h");
                return;
            }
            Some(false) => return,
            None => {}
        }
        match self.mode {
            Mode::Flood => {
                let r = self.rng.next();
                let _ = writeln!(
                    buf,
                    "\x1b[32m✓\x1b[0m case {i:>8} \x1b[2m({}ms)\x1b[0m src/module_{}/file_{}.test.ts",
                    r % 900,
                    (r >> 16) % 13,
                    (r >> 32) % 1000
                );
            }
            Mode::ClaudeLike | Mode::ClaudeSignals | Mode::ClaudeStorm | Mode::ClaudeStormHeld | Mode::ClaudeTranscripts | Mode::Light => {
                let signals = matches!(self.mode, Mode::ClaudeSignals | Mode::ClaudeTranscripts);
                // A storm: the state of frame i is working, idle, needs you in turn (`storm_every`
                // frames each); needs you leaves the cursor hidden at the end of its frames.
                let every = self.mode.storm_every();
                let storm = every.map(|every| (i / every) % 3);
                if let (Some(state), Some(every)) = (storm, every) {
                    // Each working spell turns the spinner glyph once, as Claude Code does about once a second.
                    let title = if state == 0 { if (i / every / 3).is_multiple_of(2) { '◐' } else { '◑' } } else { '✳' };
                    let _ = write!(buf, "\x1b]0;{title} Storm load\x07\x1b[?25l");
                }
                if signals {
                    // The title flips every 12 frames (Claude Code: about every 0.96 s), and every
                    // frame is drawn with the cursor hidden.
                    if i.is_multiple_of(12) {
                        let _ = write!(buf, "\x1b]0;{} Working on the load\x07", if (i / 12).is_multiple_of(2) { '◐' } else { '◑' });
                    }
                    buf.extend_from_slice(b"\x1b[?25l");
                }
                self.tokens += 20 + self.rng.next() % 40;
                // Virtual elapsed time, so the text does not depend on the clock.
                let period_ms = self.mode.period().map_or(0, |p| p.as_millis() as u64);
                let _ = write!(
                    buf,
                    "\r\x1b[2K\x1b[38;2;214;178;94m{}\x1b[0m Working… \x1b[2m({}s · {} tokens)\x1b[0m",
                    SPINNER[(i % 10) as usize],
                    i * period_ms / 1000,
                    self.tokens
                );
                if i.is_multiple_of(self.mode.line_every()) {
                    let r = self.rng.next();
                    let _ = write!(
                        buf,
                        "\r\x1b[2K\x1b[38;2;152;195;121m●\x1b[0m {} src/{}/file_{}.tsx and updating imports\r\n",
                        VERBS[(r % 4) as usize],
                        DIRS[((r >> 8) % 6) as usize],
                        (r >> 16) % 1000
                    );
                }
                if signals || storm.is_some_and(|state| state != 2) {
                    buf.extend_from_slice(b"\x1b[?25h");
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    mode: Mode,
    limit: Option<Duration>,
    seed: u64,
    /// Flood only: pace at this many KiB/s (after `burst_kib`).
    kibps: Option<u64>,
    /// Flood only: written as fast as the console accepts before the pacing starts.
    burst_kib: u64,
    /// Stop after this many frames.
    frames: Option<u64>,
    /// claude-transcripts only: what it writes beyond the Spy's load.
    load: Load,
}

/// claude-transcripts' options (see the module docs).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Load {
    /// `--collide N`: real edits in the session's folder, the first N stand-ins on shared files.
    collide: Option<u32>,
    /// `--usage`: usage records, and the other terminals' transcripts.
    usage: bool,
    /// `--turn-every S`: a turn ends every S seconds.
    turn_every: Option<u64>,
    /// `--idle-after S`: the turn ends at S seconds, and the stand-in waits at its prompt from then on.
    idle_after: Option<u64>,
    /// `--prefill-mib N`: the transcript filled to N MiB before the first call.
    prefill_mib: Option<u64>,
    /// `--subagents N`: N background subagents (2 without it), one call a second among them.
    subagents: Option<u32>,
}

/// The most `--subagents` (SM1's 40 and some room).
const SUBAGENTS_MAX: u32 = 64;

/// claude-transcripts' background subagents' ids for stand-in `seed`: 2, or `--subagents N`; none
/// for one that goes idle (`--idle-after`).
fn subagent_ids(seed: u64, load: &Load) -> Vec<String> {
    if load.idle_after.is_some() {
        return Vec::new();
    }
    (1..=u64::from(load.subagents.unwrap_or(2))).map(|k| format!("{:016x}", seed.wrapping_mul(31).wrapping_add(k))).collect()
}

/// The subagent that writes its call at second `tick`: each in turn, one a second.
fn subagent_at(agents: &[String], tick: u64) -> Option<&String> {
    if agents.is_empty() {
        return None;
    }
    agents.get((tick % agents.len() as u64) as usize)
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut mode = None;
    let mut limit = None;
    let mut load = Load::default();
    let (mut seed, mut kibps, mut burst_kib, mut frames) = (0, None, 0, None);
    let mut it = args.iter();
    let num = |flag: &str, v: Option<&String>| -> Result<u64, String> {
        let v = v.ok_or(format!("{flag} needs a value"))?;
        v.parse().map_err(|_| format!("bad {flag} {v:?}"))
    };
    while let Some(a) = it.next() {
        match a.as_str() {
            "--seed" => seed = num("--seed", it.next())?,
            "--kibps" => kibps = Some(num("--kibps", it.next())?),
            "--burst-kib" => burst_kib = num("--burst-kib", it.next())?,
            "--frames" => frames = Some(num("--frames", it.next())?),
            "--collide" => load.collide = Some(u32::try_from(num("--collide", it.next())?).map_err(|_| "bad --collide".to_string())?),
            "--usage" => load.usage = true,
            "--turn-every" => load.turn_every = Some(num("--turn-every", it.next())?),
            "--idle-after" => load.idle_after = Some(num("--idle-after", it.next())?),
            "--prefill-mib" => load.prefill_mib = Some(num("--prefill-mib", it.next())?),
            "--subagents" => load.subagents = Some(u32::try_from(num("--subagents", it.next())?).map_err(|_| "bad --subagents".to_string())?),
            _ if mode.is_none() => mode = Some(Mode::parse(a).ok_or_else(|| format!("unknown mode {a:?}"))?),
            _ if limit.is_none() => limit = Some(Duration::from_secs(a.parse().map_err(|_| format!("bad secs {a:?}"))?)),
            _ => return Err(format!("unexpected argument {a:?}")),
        }
    }
    let mode = mode.unwrap_or(Mode::ClaudeLike);
    if (kibps.is_some() || burst_kib > 0) && mode != Mode::Flood {
        return Err("--kibps and --burst-kib apply to flood only".into());
    }
    if kibps == Some(0) {
        return Err("--kibps must be positive".into());
    }
    if burst_kib > 0 && kibps.is_none() {
        return Err("--burst-kib needs --kibps (an unpaced flood is all burst)".into());
    }
    if load != Load::default() && mode != Mode::ClaudeTranscripts {
        return Err("--collide, --usage, --turn-every, --idle-after, --prefill-mib and --subagents apply to claude-transcripts only".into());
    }
    if load.subagents.is_some_and(|n| n == 0 || n > SUBAGENTS_MAX) {
        return Err(format!("--subagents must be 1 to {SUBAGENTS_MAX}"));
    }
    if load.subagents.is_some() && load.idle_after.is_some() {
        return Err("--subagents and --idle-after don't go together (a stand-in at its prompt runs no subagent)".into());
    }
    if load.idle_after.is_some() && load.turn_every.is_some() {
        return Err("--idle-after and --turn-every don't go together (one turn, or many)".into());
    }
    if load.prefill_mib.is_some_and(|n| n == 0 || n > transcripts::PREFILL_MAX_MIB) {
        return Err(format!("--prefill-mib must be 1 to {}", transcripts::PREFILL_MAX_MIB));
    }
    if load.turn_every.is_some_and(|s| s < 2 * TURN_IDLE_SECS) {
        return Err(format!("--turn-every must be at least {} s (a turn's last {TURN_IDLE_SECS} s are idle)", 2 * TURN_IDLE_SECS));
    }
    Ok(Args { mode, limit, seed, kibps, burst_kib, frames, load })
}

/// When a paced flood that has written `written` bytes may write more: `None` while still in its
/// burst. Paced against the end of the burst, so the rate does not drift.
fn paced_due(written: u64, burst_kib: u64, kibps: u64, burst_end: Instant) -> Option<Instant> {
    let paced = written.checked_sub(burst_kib * 1024)?;
    Some(burst_end + Duration::from_secs_f64(paced as f64 / (kibps * 1024) as f64))
}

/// The arguments to run with. A copy named after a mode (`claude-signals.exe`) started with none
/// runs that mode until killed, seeded by `pid`: so it can stand in for a program the supervisor
/// starts with no arguments (`KAAVA_CLAUDE_PATH`; the UI perf harness's `signals` case). `sidecar`:
/// the text of its `<exe>.args`, if there is one: more arguments, whitespace-separated.
fn stand_in_args(exe: &std::path::Path, args: &[String], pid: u32, sidecar: Option<&str>) -> Vec<String> {
    let stem = exe.file_stem().and_then(|s| s.to_str()).map(str::to_ascii_lowercase);
    match stem {
        Some(mode) if args.is_empty() && Mode::parse(&mode).is_some() => {
            let mut v = vec![mode, "--seed".into(), pid.to_string()];
            v.extend(sidecar.unwrap_or_default().split_whitespace().map(String::from));
            v
        }
        _ => args.to_vec(),
    }
}

fn main() {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe().unwrap_or_default();
    let sidecar = std::fs::read_to_string(format!("{}.args", exe.display())).ok();
    let argv = stand_in_args(&exe, &given, std::process::id(), sidecar.as_deref());
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("kaava-loadgen: {e}\nusage: kaava-loadgen <claude-like|claude-signals|claude-storm|claude-storm-held|claude-transcripts|light|flood> [secs] [--seed N] [--kibps N [--burst-kib N]] [--frames N] [--collide N] [--usage] [--turn-every S]");
            std::process::exit(2);
        }
    };
    if args.mode == Mode::ClaudeTranscripts {
        let sidecar = std::path::PathBuf::from(format!("{}.claude-dir", exe.display()));
        match std::fs::read_to_string(&sidecar) {
            Ok(dir) => transcripts::start(std::path::PathBuf::from(dir.trim()), args.seed, args.load),
            Err(e) => {
                eprintln!("kaava-loadgen: claude-transcripts needs {}: {e}", sidecar.display());
                std::process::exit(2);
            }
        }
    }
    let mut generator = Gen::new(args.mode, args.seed).with_turns(args.load.turn_every).with_idle_after(args.load.idle_after);
    let mut out = std::io::stdout().lock();
    let mut buf = Vec::with_capacity(512);
    let start = Instant::now();
    let mut next = start;
    let (mut written, mut burst_end) = (0u64, None);
    loop {
        if args.limit.is_some_and(|l| start.elapsed() >= l) || args.frames.is_some_and(|n| generator.frame >= n) {
            break;
        }
        // `--idle-after`: at its prompt for good, nothing to draw.
        if generator.parked() {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        buf.clear();
        generator.next_frame(&mut buf);
        // Stdout is line-buffered: a flood is one console write per line, as a test runner's is.
        if out.write_all(&buf).and_then(|()| out.flush()).is_err() {
            return; // the console has gone
        }
        written += buf.len() as u64;
        if let Some(kibps) = args.kibps {
            let end = if written >= args.burst_kib * 1024 { *burst_end.get_or_insert_with(Instant::now) } else { start };
            // Sleeps only when 2 ms or more ahead: a line takes far less than a sleep's resolution.
            if let Some(wait) = paced_due(written, args.burst_kib, kibps, end).and_then(|due| due.checked_duration_since(Instant::now()))
                && wait >= Duration::from_millis(2)
            {
                std::thread::sleep(wait);
            }
        } else if let Some(period) = args.mode.period() {
            // Paced against the start, not the previous frame, so the rate does not drift.
            next += period;
            if let Some(wait) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
    }
}

/// `claude-transcripts`: what a working Claude Code writes to disk (see the module docs), on a
/// thread of its own, made-up content only. Its records have the shapes of the Claude fixtures
/// (`tests/fixtures/claude-sessions`).
mod transcripts {
    use std::{
        io::Write,
        path::{Path, PathBuf},
        time::Duration,
    };

    use kaava_supervisor::{
        agents::claude::{clock, folder},
        session::new_key,
    };

    use super::{Load, TURN_IDLE_SECS};

    /// The shared pool `--collide` edits from (the radar plan's X1: "a pool of 50").
    pub const POOL: u64 = 50;
    /// The slots a stand-in can claim (`--collide`, `--usage`).
    const SLOTS: u32 = 256;
    /// R2's build storm: files written a second under `target\` and `node_modules\`.
    const BUILD_PER_SECOND: u32 = 400;
    /// The most `--prefill-mib` fills (V6's fixture is 64).
    pub const PREFILL_MAX_MIB: u64 = 256;
    /// The files `--prefill-mib`'s calls name: review_load.py's 200 dirty files.
    pub const PREFILL_FILES: u64 = 200;
    /// Each prefilled answer's made-up output, in bytes (about 8 KB a call and its answer).
    const PREFILL_ANSWER: usize = 8000;

    pub fn start(claude: PathBuf, seed: u64, load: Load) {
        let _ = std::thread::Builder::new().name("transcripts".into()).spawn(move || run(&claude, seed, load));
    }

    fn append(path: &Path, line: &str) {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }

    fn record(kind: &str, id: &str, cwd: &str, agent: Option<&str>, message: serde_json::Value) -> String {
        let mut r = serde_json::json!({"parentUuid": null, "isSidechain": agent.is_some(), "type": kind, "uuid": new_key(), "timestamp": clock::now_iso(), "userType": "external", "entrypoint": "cli", "cwd": cwd, "sessionId": id, "version": "loadgen", "message": message});
        if let Some(a) = agent {
            r["agentId"] = serde_json::Value::String(a.into());
        }
        r.to_string()
    }

    /// `--usage`: an assistant record as Claude Code writes it, with its API message's id, the
    /// request's, the model and its usage (`n` makes the ids its own).
    pub fn with_usage(line: &str, n: u64) -> String {
        let Ok(mut r) = serde_json::from_str::<serde_json::Value>(line) else { return line.into() };
        if r["type"] != "assistant" {
            return line.into();
        }
        let tag = format!("{n:016x}{}", &new_key()[..8]);
        r["requestId"] = format!("req_loadgen{tag}").into();
        r["message"]["id"] = format!("msg_loadgen{tag}").into();
        r["message"]["model"] = "claude-opus-5-5".into();
        r["message"]["usage"] = serde_json::json!({"input_tokens": 3 + n % 7, "output_tokens": 40 + n % 300, "cache_creation_input_tokens": 120 + n % 50, "cache_read_input_tokens": 18_000 + n % 4000});
        r.to_string()
    }

    /// Which files a stand-in's calls name (see the module docs): its own made-up paths, or with
    /// `--collide`, real ones in its folder: the shared pool for the first N slots, files of its own
    /// for the rest.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Files {
        /// Made-up paths under `C:\work\s<seed>`: never written, never another stand-in's.
        Own { seed: u64 },
        /// Real files under the folder `cwd`: `src\file_<k>.ts` of the pool when `shared`, else
        /// `own\s<slot>\file_<k>.ts`.
        Real { cwd: String, slot: u32, shared: bool },
    }

    impl Files {
        pub fn new(load: &Load, seed: u64, cwd: &str, slot: Option<u32>) -> Self {
            match (load.collide, slot) {
                (Some(n), Some(slot)) => Files::Real { cwd: cwd.trim_end_matches('\\').into(), slot, shared: slot < n },
                _ => Files::Own { seed },
            }
        }

        /// The file call `n` reads.
        pub fn read(&self, n: u64) -> String {
            match self {
                Files::Own { seed } => format!("C:\\work\\s{seed}\\src\\file_{}.ts", n % 97),
                Files::Real { .. } => self.edit(n),
            }
        }

        /// The file call `n` edits.
        pub fn edit(&self, n: u64) -> String {
            match self {
                Files::Own { seed } => format!("C:\\work\\s{seed}\\src\\file_{}.ts", n % 89),
                Files::Real { cwd, shared: true, .. } => format!("{cwd}\\src\\file_{}.ts", n % POOL),
                Files::Real { cwd, slot, shared: false } => format!("{cwd}\\own\\s{slot}\\file_{}.ts", n % POOL),
            }
        }

        /// Whether an edit writes the file (as Claude's Edit tool does once its call is recorded).
        pub fn written(&self) -> bool {
            matches!(self, Files::Real { .. })
        }
    }

    /// The call number that is an edit (`n % 3 == 1`) of pool file `k` (`n % 50 == k`).
    pub fn edit_of(k: u64) -> u64 {
        // n = 50 j + k, and 50 ≡ 2 (mod 3): 2 j + k ≡ 1, so j ≡ 2 (1 − k) (mod 3).
        let j = (2 * (4 - k % 3)) % 3;
        POOL * j + k
    }

    pub fn call(tid: &str, n: u64, files: &Files) -> serde_json::Value {
        let (name, input) = match n % 3 {
            0 => ("Read", serde_json::json!({"file_path": files.read(n)})),
            1 => ("Edit", serde_json::json!({"file_path": files.edit(n), "old_string": "a", "new_string": "b"})),
            _ => ("PowerShell", serde_json::json!({"command": "cargo test -p kaava-ipc", "description": "made up"})),
        };
        serde_json::json!({"role": "assistant", "content": [{"type": "tool_use", "id": tid, "name": name, "input": input}], "stop_reason": "tool_use"})
    }

    /// Call `n`'s edit done on disk, if it is an edit of a real file: a line appended.
    fn edit_file(n: u64, files: &Files) {
        if n % 3 != 1 || !files.written() {
            return;
        }
        let path = PathBuf::from(files.edit(n));
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        append(&path, &format!("// edit {n}"));
    }

    fn answer(tid: &str) -> serde_json::Value {
        serde_json::json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": tid, "is_error": false, "content": "made-up output"}]})
    }

    /// The lowest free slot under `claude\loadgen` (each stand-in claims one, so the first N to
    /// start are told apart without talking to each other), or `None`.
    pub fn claim_slot(claude: &Path) -> Option<u32> {
        let dir = claude.join("loadgen");
        std::fs::create_dir_all(&dir).ok()?;
        (0..SLOTS).find(|k| std::fs::OpenOptions::new().write(true).create_new(true).open(dir.join(format!("slot-{k}"))).is_ok())
    }

    /// What second `tick` of a turn of `every` seconds is (`--turn-every`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Turn {
        Working,
        /// The turn's last call answered: an end_turn record, the pid file `idle`.
        Ends,
        Idle,
        /// The next turn: a prompt, the pid file `busy`.
        Prompt,
        /// `--idle-after`: past its one turn, at its prompt for good: nothing more is written.
        Parked,
    }

    /// What second `tick` is under `load`: `--idle-after`'s one turn (then [`Turn::Parked`]), or
    /// `--turn-every`'s.
    pub fn phase_of(tick: u64, load: &Load) -> Turn {
        match load.idle_after {
            Some(s) if tick == s => Turn::Ends,
            Some(s) if tick > s => Turn::Parked,
            _ => turn(tick, load.turn_every),
        }
    }

    /// `--prefill-mib`'s file for call `k`: one of [`PREFILL_FILES`] under `cwd`.
    pub fn prefill_file(cwd: &str, k: u64) -> String {
        let k = k % PREFILL_FILES;
        format!("{}\\src\\d{}\\f{}.rs", cwd.trim_end_matches('\\'), k / 100, k % 100)
    }

    /// `--prefill-mib`: the lead's transcript `lead` filled to `mib` MiB with calls and their answers
    /// (a Read, an Edit of [`prefill_file`], a command, in turn), the made-up output the same for
    /// every seed. Returns the calls written.
    pub fn prefill(lead: &Path, id: &str, cwd: &str, mib: u64) -> u64 {
        let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(lead) else { return 0 };
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        let output = "made-up output ".repeat(PREFILL_ANSWER / 15);
        let (want, mut wrote, mut k) = (mib * 1024 * 1024, 0u64, 0u64);
        while wrote < want {
            let tid = format!("toolu_prefill_{k}");
            let (name, input) = match k % 3 {
                0 => ("Read", serde_json::json!({"file_path": prefill_file(cwd, k / 3)})),
                1 => ("Edit", serde_json::json!({"file_path": prefill_file(cwd, k / 3), "old_string": "a", "new_string": "b"})),
                _ => ("PowerShell", serde_json::json!({"command": "cargo test", "description": "made up"})),
            };
            let call = record("assistant", id, cwd, None, serde_json::json!({"role": "assistant", "content": [{"type": "tool_use", "id": tid, "name": name, "input": input}], "stop_reason": "tool_use"}));
            let answer = record("user", id, cwd, None, serde_json::json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": tid, "is_error": false, "content": output}]}));
            if writeln!(w, "{call}\n{answer}").is_err() {
                break;
            }
            wrote += (call.len() + answer.len() + 2) as u64;
            k += 1;
        }
        let _ = w.flush();
        k
    }

    pub fn turn(tick: u64, every: Option<u64>) -> Turn {
        let Some(every) = every else { return Turn::Working };
        let at = tick % every;
        match at {
            0 if tick > 0 => Turn::Prompt,
            _ if at == every - TURN_IDLE_SECS => Turn::Ends,
            _ if at > every - TURN_IDLE_SECS => Turn::Idle,
            _ => Turn::Working,
        }
    }

    fn pid_file(sessions: &Path, pid: u32, id: &str, cwd: &str, proc_start: u64, status: &str) -> bool {
        let text = format!("{{\"pid\":{pid},\"sessionId\":\"{id}\",\"cwd\":{},\"startedAt\":0,\"procStart\":\"{proc_start}\",\"version\":\"loadgen\",\"kind\":\"interactive\",\"entrypoint\":\"cli\",\"status\":\"{status}\"}}", serde_json::to_string(cwd).unwrap_or_default());
        let tmp = sessions.join(format!("{pid}.json.tmp"));
        std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, sessions.join(format!("{pid}.json"))).is_ok()
    }

    /// R2's build storm (scripts/repo-safety/rs_watch.py `build_writer`): files rewritten under
    /// `target\` and `node_modules\` of `root`, [`BUILD_PER_SECOND`] a second, in tenths.
    fn build_storm(root: PathBuf, seed: u64) {
        let _ = std::thread::Builder::new().name("build".into()).spawn(move || {
            let dirs = [root.join("target").join("debug").join("deps"), root.join("node_modules").join(".pnpm").join("pkg@1.0.0").join("node_modules").join("pkg")];
            for d in &dirs {
                let _ = std::fs::create_dir_all(d);
            }
            let mut rng = super::SplitMix64(seed);
            loop {
                for i in 0..BUILD_PER_SECOND / 10 {
                    let bytes: Vec<u8> = (0..32).flat_map(|_| rng.next().to_le_bytes()).collect();
                    let _ = std::fs::write(dirs[(i % 2) as usize].join(format!("o{i}.bin")), bytes);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
    }

    fn run(claude: &Path, seed: u64, load: Load) {
        let pid = std::process::id();
        let id = new_key();
        let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let proc_start = kaava_ipc::endpoint::process_started(pid).unwrap_or(0);
        let sessions = claude.join("sessions");
        let _ = std::fs::create_dir_all(&sessions);
        let slot = if load.collide.is_some() || load.usage { claim_slot(claude) } else { None };
        let files = Files::new(&load, seed, &cwd, slot);
        if !pid_file(&sessions, pid, &id, &cwd, proc_start, "busy") {
            return;
        }
        // R2's build storm, but not for a stand-in that goes idle (`--idle-after`: nothing changes then).
        if load.collide.is_some() && slot == Some(0) && load.idle_after.is_none() {
            build_storm(PathBuf::from(&cwd), seed);
        }
        let mut n_usage = 0u64;
        let mut usage = |line: String| {
            if !load.usage {
                return line;
            }
            n_usage += 1;
            with_usage(&line, n_usage)
        };
        let project = claude.join("projects").join(folder::encode(&cwd));
        let subagents = project.join(&id).join("subagents");
        let _ = std::fs::create_dir_all(&subagents);
        let lead = project.join(format!("{id}.jsonl"));
        if let Some(mib) = load.prefill_mib {
            prefill(&lead, &id, &cwd, mib);
        }
        // `--usage`: the first two stand-ins each also write another terminal's conversation.
        let other = (load.usage && slot.is_some_and(|s| s < 2)).then(|| {
            let ocwd = format!("C:\\other\\terminal{}", slot.unwrap_or(0));
            let dir = claude.join("projects").join(folder::encode(&ocwd));
            let _ = std::fs::create_dir_all(&dir);
            let oid = new_key();
            (dir.join(format!("{oid}.jsonl")), oid, ocwd)
        });
        // Two background subagents (`--subagents N`: N), but none for a stand-in that goes idle
        // (`--idle-after`: at its prompt, nothing of it runs).
        let agents = crate::subagent_ids(seed, &load);
        for a in &agents {
            let tid = format!("toolu_{a}");
            append(&lead, &usage(record("assistant", &id, &cwd, None, serde_json::json!({"role": "assistant", "content": [{"type": "tool_use", "id": tid, "name": "Agent", "input": {"description": "Made-up background work", "subagent_type": "general-purpose", "prompt": "made up"}}]}))));
            let mut r: serde_json::Value = serde_json::from_str(&record("user", &id, &cwd, None, answer(&tid))).unwrap_or_default();
            r["toolUseResult"] = serde_json::json!({"isAsync": true, "status": "async_launched", "agentId": a, "description": "Made-up background work"});
            append(&lead, &r.to_string());
            let meta = serde_json::json!({"agentType": "general-purpose", "description": "Made-up background work", "toolUseId": tid, "spawnDepth": 1, "model": "loadgen"});
            let (m, t) = (subagents.join(format!("agent-{a}.meta.json")), subagents.join(format!("agent-{a}.meta.json.tmp")));
            if std::fs::write(&t, meta.to_string()).is_ok() {
                let _ = std::fs::rename(&t, &m);
            }
        }
        // `--collide`: first, an edit of each file of its pool (a refactor's first pass), so every
        // collision is there within seconds and then only its times change ("banners shown and
        // static", X1); the others the same on their own files, so the two loads match.
        if files.written() {
            for k in 0..POOL {
                let tid = format!("toolu_first_{k}");
                append(&lead, &usage(record("assistant", &id, &cwd, None, call(&tid, edit_of(k), &files))));
                edit_file(edit_of(k), &files);
                append(&lead, &record("user", &id, &cwd, None, answer(&tid)));
            }
        }
        let blob = format!("{{\"type\":\"api-request-blob\",\"sessionId\":\"{id}\",\"blob\":\"{}\"}}", "x".repeat(300 * 1024));
        let mut open: Option<String> = None;
        let mut tick = 0u64;
        loop {
            let phase = phase_of(tick, &load);
            match phase {
                Turn::Parked => loop {
                    std::thread::sleep(Duration::from_secs(3600));
                },
                Turn::Ends => {
                    if let Some(tid) = open.take() {
                        append(&lead, &record("user", &id, &cwd, None, answer(&tid)));
                    }
                    append(&lead, &usage(record("assistant", &id, &cwd, None, serde_json::json!({"role": "assistant", "content": [{"type": "text", "text": "Made-up summary."}], "stop_reason": "end_turn"}))));
                    pid_file(&sessions, pid, &id, &cwd, proc_start, "idle");
                }
                Turn::Prompt => {
                    append(&lead, &record("user", &id, &cwd, None, serde_json::json!({"role": "user", "content": "Made-up prompt."})));
                    pid_file(&sessions, pid, &id, &cwd, proc_start, "busy");
                }
                Turn::Idle | Turn::Working => {}
            }
            // `--idle-after`: its one turn has ended; at its prompt from here, nothing more written.
            if phase == Turn::Ends && load.idle_after.is_some() {
                std::thread::sleep(Duration::from_secs(1));
                tick += 1;
                continue;
            }
            // The lead, while it works: a call on even seconds, its answer on odd ones; a turn's
            // blob every 10 s.
            if matches!(phase, Turn::Working | Turn::Prompt) {
                if tick.is_multiple_of(2) {
                    let tid = format!("toolu_lead_{tick}");
                    append(&lead, &usage(record("assistant", &id, &cwd, None, call(&tid, tick / 2, &files))));
                    edit_file(tick / 2, &files);
                    open = Some(tid);
                } else if let Some(tid) = open.take() {
                    append(&lead, &record("user", &id, &cwd, None, answer(&tid)));
                }
                if tick.is_multiple_of(10) {
                    append(&lead, &blob);
                }
            }
            // The subagents (background work, through the lead's idle ends too): a whole call a
            // second among them, in turn (the default two: each every 2 s, a second apart).
            if let Some(a) = crate::subagent_at(&agents, tick) {
                let tid = format!("toolu_{a}_{tick}");
                let file = subagents.join(format!("agent-{a}.jsonl"));
                append(&file, &usage(record("assistant", &id, &cwd, Some(a), call(&tid, tick, &files))));
                edit_file(tick, &files);
                append(&file, &record("user", &id, &cwd, Some(a), answer(&tid)));
            }
            // The plugin's noise: another program's transcript in the same folder (`--usage`: 5
            // usage lines in each, an SDK session's).
            let noise = project.join(format!("agent-{:07x}.jsonl", ((u64::from(pid) << 20) | tick) & 0xfff_ffff));
            append(&noise, "{\"type\":\"queue-operation\",\"operation\":\"enqueue\",\"sessionId\":\"00000000-0000-4000-8000-000000000000\"}");
            if load.usage {
                let sid = new_key();
                for k in 0..5 {
                    let mut r: serde_json::Value = serde_json::from_str(&usage(record("assistant", &sid, &cwd, None, serde_json::json!({"role": "assistant", "content": [{"type": "text", "text": "made up"}]})))).unwrap_or_default();
                    r["entrypoint"] = "sdk-ts".into();
                    r["message"]["id"] = format!("msg_noise{tick:x}{k}{}", &sid[..8]).into();
                    append(&noise, &r.to_string());
                }
            }
            // Another terminal's conversation: a usage line every 2 s.
            if let Some((path, oid, ocwd)) = &other
                && tick.is_multiple_of(2)
            {
                append(path, &usage(record("assistant", oid, ocwd, None, serde_json::json!({"role": "assistant", "content": [{"type": "text", "text": "made up"}], "stop_reason": "end_turn"}))));
            }
            std::thread::sleep(Duration::from_secs(1));
            tick += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(mode: Mode, seed: u64, n: usize) -> Vec<String> {
        let mut g = Gen::new(mode, seed);
        (0..n)
            .map(|_| {
                let mut b = Vec::new();
                g.next_frame(&mut b);
                String::from_utf8(b).unwrap()
            })
            .collect()
    }

    /// Nothing is due during the burst; after it, bytes are due at the rate, from its end.
    #[test]
    fn a_paced_flood_is_due_at_its_rate_after_its_burst() {
        let t = Instant::now();
        assert_eq!(paced_due(1023, 1, 4, t), None);
        assert_eq!(paced_due(1024, 1, 4, t), Some(t));
        assert_eq!(paced_due(1024 + 4096, 1, 4, t), Some(t + Duration::from_secs(1)));
        assert_eq!(paced_due(2048, 0, 4, t), Some(t + Duration::from_millis(500)));
    }

    #[test]
    fn splitmix64_matches_the_reference_vectors() {
        // Published outputs of the reference implementation for seed 0.
        let mut r = SplitMix64(0);
        assert_eq!(r.next(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(r.next(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(r.next(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn flood_lines_are_exact_for_a_seed() {
        let f = frames(Mode::Flood, 0, 2);
        assert_eq!(f[0], "\x1b[32m✓\x1b[0m case        0 \x1b[2m(835ms)\x1b[0m src/module_10/file_33.test.ts\n");
        assert_eq!(f[1], "\x1b[32m✓\x1b[0m case        1 \x1b[2m(0ms)\x1b[0m src/module_10/file_634.test.ts\n");
    }

    #[test]
    fn claude_like_frames_are_exact_for_a_seed() {
        let f = frames(Mode::ClaudeLike, 0, 2);
        assert_eq!(
            f[0],
            "\r\x1b[2K\x1b[38;2;214;178;94m⠋\x1b[0m Working… \x1b[2m(0s · 35 tokens)\x1b[0m\
             \r\x1b[2K\x1b[38;2;152;195;121m●\x1b[0m Reading src/utils/file_225.tsx and updating imports\r\n"
        );
        assert_eq!(f[1], "\r\x1b[2K\x1b[38;2;214;178;94m⠙\x1b[0m Working… \x1b[2m(0s · 94 tokens)\x1b[0m");
    }

    #[test]
    fn claude_signals_frames_are_claude_like_frames_with_the_cursor_hidden_and_a_title_each_second() {
        let (plain, signals) = (frames(Mode::ClaudeLike, 0, 25), frames(Mode::ClaudeSignals, 0, 25));
        for (i, (p, s)) in plain.iter().zip(&signals).enumerate() {
            let title = match i {
                0 | 24 => "\x1b]0;◐ Working on the load\x07",
                12 => "\x1b]0;◑ Working on the load\x07",
                _ => "",
            };
            assert_eq!(*s, format!("{title}\x1b[?25l{p}\x1b[?25h"), "frame {i}");
        }
        assert_eq!(Mode::parse("claude-signals"), Some(Mode::ClaudeSignals));
        assert_eq!(Mode::ClaudeSignals.period(), Mode::ClaudeLike.period());
    }

    /// The status storm of gate K5: Claude Code's three states in turn (working with a spinner
    /// title, idle with the `✳` title, needs you with the cursor left hidden), one per frame at
    /// 10 frames a second, or each held for 4 claude-like frames (332 ms, past the 300 ms settle).
    #[test]
    fn a_storm_turns_working_idle_and_needs_you_in_turn() {
        let state = |f: &str| {
            let title = f.split("\x1b]0;").nth(1).and_then(|t| t.split('\x07').next()).expect("a title in every storm frame");
            let hidden = f.rfind("\x1b[?25l") > f.rfind("\x1b[?25h");
            match (title.starts_with('✳'), hidden) {
                (false, false) => "working",
                (true, false) => "idle",
                (true, true) => "needs you",
                (false, true) => "working, hidden",
            }
        };
        let storm: Vec<_> = frames(Mode::ClaudeStorm, 0, 7).iter().map(|f| state(f)).collect();
        assert_eq!(storm, ["working", "idle", "needs you", "working", "idle", "needs you", "working"]);
        assert_eq!(Mode::ClaudeStorm.period(), Some(Duration::from_millis(100)), "10 changes a second");
        let held: Vec<_> = frames(Mode::ClaudeStormHeld, 0, 13).iter().map(|f| state(f)).collect();
        assert_eq!(held, [["working"; 4], ["idle"; 4], ["needs you"; 4], ["working"; 4]].concat()[..13]);
        assert!(Mode::ClaudeStormHeld.period().unwrap() * 4 > Duration::from_millis(300), "each state outlasts the settle");
        // Each working spell turns the spinner glyph; the storm's frames are claude-like frames.
        let titles: Vec<_> = frames(Mode::ClaudeStorm, 0, 7).iter().map(|f| f.chars().nth(4).unwrap()).collect();
        assert_eq!(titles, ['◐', '✳', '✳', '◑', '✳', '✳', '◐']);
        assert!(frames(Mode::ClaudeStorm, 0, 1)[0].contains("Working… "));
        assert_eq!((Mode::parse("claude-storm"), Mode::parse("claude-storm-held")), (Some(Mode::ClaudeStorm), Some(Mode::ClaudeStormHeld)));
    }

    #[test]
    fn status_modes_print_a_line_on_their_own_cadence() {
        let lines = |mode| frames(mode, 9, 25).iter().enumerate().filter(|(_, f)| f.contains("\r\n")).map(|(i, _)| i).collect::<Vec<_>>();
        assert_eq!(lines(Mode::ClaudeLike), [0, 6, 12, 18, 24]);
        assert_eq!(lines(Mode::Light), [0, 10, 20]);
        // Light shows one second per frame, claude-like 83 ms.
        assert!(frames(Mode::Light, 9, 4)[3].contains("(3s ·"));
        assert!(frames(Mode::ClaudeLike, 9, 13)[12].contains("(0s ·"));
        assert!(frames(Mode::ClaudeLike, 9, 14)[13].contains("(1s ·"));
    }

    #[test]
    fn same_seed_same_stream_and_seeds_differ() {
        for mode in [Mode::ClaudeLike, Mode::Light, Mode::Flood] {
            assert_eq!(frames(mode, 7, 500), frames(mode, 7, 500), "{mode:?}");
            assert_ne!(frames(mode, 7, 500), frames(mode, 8, 500), "{mode:?}");
        }
    }

    /// Copied under a mode's name and started with no arguments (as the supervisor starts
    /// `KAAVA_CLAUDE_PATH`), it runs that mode until killed, seeded by its process id.
    #[test]
    fn a_copy_named_after_a_mode_runs_that_mode_when_given_no_arguments() {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let exe = std::path::Path::new(r"C:\run\standin\claude-signals.exe");
        assert_eq!(stand_in_args(exe, &[], 4242, None), s(&["claude-signals", "--seed", "4242"]));
        assert_eq!(stand_in_args(std::path::Path::new(r"C:\x\Flood.EXE"), &[], 7, None), s(&["flood", "--seed", "7"]), "Windows names ignore case");
        assert_eq!(stand_in_args(exe, &s(&["light", "5"]), 4242, None), s(&["light", "5"]), "arguments win");
        assert_eq!(stand_in_args(std::path::Path::new(r"C:\x\kaava-loadgen.exe"), &[], 1, None), s(&[]), "its own name: the default mode");
        let parsed = parse_args(&stand_in_args(exe, &[], 9, None)).unwrap();
        assert_eq!((parsed.mode, parsed.seed, parsed.limit), (Mode::ClaudeSignals, 9, None));
    }

    #[test]
    fn args_take_a_mode_optional_secs_and_a_seed() {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            parse_args(&s(&["flood", "5", "--seed", "3"])),
            Ok(Args { mode: Mode::Flood, limit: Some(Duration::from_secs(5)), seed: 3, kibps: None, burst_kib: 0, frames: None, load: Load::default() })
        );
        assert_eq!(parse_args(&s(&["--seed", "4", "light"])), Ok(Args { mode: Mode::Light, limit: None, seed: 4, kibps: None, burst_kib: 0, frames: None, load: Load::default() }));
        assert_eq!(parse_args(&s(&[])), Ok(Args { mode: Mode::ClaudeLike, limit: None, seed: 0, kibps: None, burst_kib: 0, frames: None, load: Load::default() }));
        assert_eq!(
            parse_args(&s(&["flood", "--kibps", "384", "--burst-kib", "8192"])),
            Ok(Args { mode: Mode::Flood, limit: None, seed: 0, kibps: Some(384), burst_kib: 8192, frames: None, load: Load::default() })
        );
        assert_eq!(parse_args(&s(&["flood", "--frames", "10000"])).map(|a| a.frames), Ok(Some(10_000)));
        assert!(parse_args(&s(&["flood", "--frames"])).is_err());
        assert!(parse_args(&s(&["light", "--kibps", "10"])).is_err());
        assert!(parse_args(&s(&["flood", "--kibps", "0"])).is_err());
        assert!(parse_args(&s(&["flood", "--burst-kib", "10"])).is_err());
        assert!(parse_args(&s(&["fast"])).is_err());
        assert!(parse_args(&s(&["flood", "x"])).is_err());
        assert!(parse_args(&s(&["flood", "--seed"])).is_err());
        assert!(parse_args(&s(&["flood", "1", "2"])).is_err());
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// The radar's, the forecaster's and the review's loads are claude-transcripts' options only;
    /// a turn needs room for its 3 idle seconds.
    #[test]
    fn transcripts_take_collide_usage_and_turn_every() {
        let a = parse_args(&s(&["claude-transcripts", "--collide", "8", "--usage", "--turn-every", "60"])).unwrap();
        assert_eq!(a.load, Load { collide: Some(8), usage: true, turn_every: Some(60), ..Load::default() });
        assert_eq!(parse_args(&s(&["claude-transcripts"])).unwrap().load, Load::default(), "the Spy's A1 load: none of them");
        assert_eq!(parse_args(&s(&["claude-transcripts", "--collide", "0"])).unwrap().load.collide, Some(0), "real edits, none shared: X1's comparison");
        for other in ["claude-signals", "claude-like", "flood"] {
            for opt in [&["--collide", "2"][..], &["--usage"], &["--turn-every", "60"]] {
                assert!(parse_args(&[s(&[other]), s(opt)].concat()).is_err(), "{other} {opt:?}");
            }
        }
        assert!(parse_args(&s(&["claude-transcripts", "--turn-every", "5"])).is_err());
        assert_eq!(parse_args(&s(&["claude-transcripts", "--turn-every", "6"])).unwrap().load.turn_every, Some(6));
        assert!(parse_args(&s(&["claude-transcripts", "--collide"])).is_err());
        assert!(parse_args(&s(&["claude-transcripts", "--collide", "-1"])).is_err());
    }

    /// SM1's load: N subagents, one call a second among them whatever N; the default two as before
    /// (the same ids, each every 2 s); none at a prompt; out of range or idle refused.
    #[test]
    fn subagents_take_turns_one_a_second() {
        let a = parse_args(&s(&["claude-transcripts", "--subagents", "40"])).unwrap();
        assert_eq!(a.load.subagents, Some(40));
        let ids = subagent_ids(7, &a.load);
        assert_eq!(ids.len(), 40);
        assert_eq!(ids.iter().collect::<std::collections::HashSet<_>>().len(), 40, "distinct");
        let two = subagent_ids(7, &Load::default());
        assert_eq!(two, vec![format!("{:016x}", 7u64 * 31 + 1), format!("{:016x}", 7u64 * 31 + 2)], "the default two, as before");
        assert_eq!(ids[..2], two[..], "the first two are the default's");
        let by_tick: Vec<&String> = (0..80).filter_map(|t| subagent_at(&ids, t)).collect();
        assert_eq!(by_tick.len(), 80, "one call every second");
        for id in &ids {
            assert_eq!(by_tick.iter().filter(|x| **x == id).count(), 2, "each every 40 s");
        }
        assert_eq!((subagent_at(&two, 0), subagent_at(&two, 1), subagent_at(&two, 2)), (Some(&two[0]), Some(&two[1]), Some(&two[0])));
        assert_eq!(subagent_at(&[], 5), None);
        assert!(subagent_ids(7, &Load { idle_after: Some(5), ..Load::default() }).is_empty());
        for bad in [&["claude-transcripts", "--subagents", "0"][..], &["claude-transcripts", "--subagents", "65"], &["claude-transcripts", "--subagents"], &["claude-signals", "--subagents", "4"], &["claude-transcripts", "--subagents", "4", "--idle-after", "5"]] {
            assert!(parse_args(&s(bad)).is_err(), "{bad:?}");
        }
        assert_eq!(parse_args(&s(&["claude-transcripts", "--subagents", "64"])).unwrap().load.subagents, Some(64));
    }

    /// A stand-in the supervisor starts bare takes its options from `<exe>.args`; given arguments
    /// still win, and a copy with no sidecar runs as before.
    #[test]
    fn a_bare_stand_in_takes_its_options_from_its_sidecar() {
        let exe = std::path::Path::new(r"C:\run\standin\claude-transcripts.exe");
        let argv = stand_in_args(exe, &[], 77, Some("--collide 4\r\n--usage\n"));
        assert_eq!(argv, s(&["claude-transcripts", "--seed", "77", "--collide", "4", "--usage"]));
        assert_eq!(parse_args(&argv).unwrap().load, Load { collide: Some(4), usage: true, ..Load::default() });
        assert_eq!(stand_in_args(exe, &[], 77, None), s(&["claude-transcripts", "--seed", "77"]));
        assert_eq!(stand_in_args(exe, &s(&["light"]), 77, Some("--usage")), s(&["light"]), "arguments win");
    }

    /// A1's stand-ins each edit files of their own (no collision banner from the load); with
    /// `--collide N` the first N slots share the pool in their folder and the rest keep their own.
    #[test]
    fn each_stand_in_edits_its_own_files_unless_it_is_one_of_the_colliding_n() {
        use transcripts::{Files, POOL};
        let plain = Load::default();
        let (a, b) = (Files::new(&plain, 101, r"C:\w", Some(0)), Files::new(&plain, 102, r"C:\w", Some(1)));
        let edits = |f: &Files| (0..300).map(|n| f.edit(n)).collect::<std::collections::HashSet<_>>();
        assert!(edits(&a).is_disjoint(&edits(&b)), "no file edited by two stand-ins");
        assert!(!a.written(), "A1's edits are made up: nothing is written");
        assert_eq!(a.edit(1), r"C:\work\s101\src\file_1.ts");
        let collide = Load { collide: Some(2), ..Load::default() };
        let f = |slot| Files::new(&collide, 9, r"C:\fx\wt-a\", Some(slot));
        assert_eq!(f(0).edit(53), r"C:\fx\wt-a\src\file_3.ts");
        assert_eq!(edits(&f(0)), edits(&f(1)), "the first N share the pool");
        assert_eq!(edits(&f(0)).len(), POOL as usize, "a pool of 50");
        assert!(edits(&f(2)).is_disjoint(&edits(&f(0))), "slot N and on: files of their own");
        assert!(edits(&f(2)).is_disjoint(&edits(&f(3))));
        assert_eq!(f(2).edit(1), r"C:\fx\wt-a\own\s2\file_1.ts");
        assert!(f(0).written() && f(2).written(), "the radar's edits are real");
        assert_eq!(f(0).read(4), f(0).edit(4), "reads stay in the folder");
        assert_eq!(Files::new(&collide, 9, r"C:\w", None), Files::Own { seed: 9 }, "no slot: its own made-up files");
    }

    /// `--collide`'s first pass: one Edit call of every file of the pool, so each collision is up
    /// at once.
    #[test]
    fn the_first_pass_edits_every_file_of_the_pool_once() {
        use transcripts::{Files, POOL, call, edit_of};
        let f = Files::new(&Load { collide: Some(8), ..Load::default() }, 1, r"C:\fx\repo", Some(3));
        let mut seen = std::collections::HashSet::new();
        for k in 0..POOL {
            let c = call("t", edit_of(k), &f);
            assert_eq!(c["content"][0]["name"], "Edit", "file {k}");
            assert_eq!(c["content"][0]["input"]["file_path"], format!(r"C:\fx\repo\src\file_{k}.ts"));
            seen.insert(edit_of(k));
        }
        assert_eq!(seen.len(), POOL as usize);
    }

    /// Slots are claimed lowest first, each once, so the first N stand-ins to start are the N.
    #[test]
    fn slots_are_claimed_lowest_first_each_once() {
        let dir = tempfile::tempdir().unwrap();
        let claims: Vec<_> = (0..4).map(|_| transcripts::claim_slot(dir.path())).collect();
        assert_eq!(claims, [Some(0), Some(1), Some(2), Some(3)]);
        std::fs::remove_file(dir.path().join("loadgen").join("slot-1")).unwrap();
        assert_eq!(transcripts::claim_slot(dir.path()), Some(1), "a freed slot is the next one claimed");
    }

    /// `--usage`: every assistant record is a usage record the forecaster's parser counts, each
    /// with ids of its own; other records are left as they are.
    #[test]
    fn usage_records_parse_as_the_forecaster_reads_them() {
        use kaava_supervisor::usage::record::{self, Record};
        let line = r#"{"type":"assistant","sessionId":"s1","timestamp":"2026-11-26T10:00:00.000Z","entrypoint":"cli","message":{"role":"assistant","content":[]}}"#;
        let (u1, u2) = (transcripts::with_usage(line, 1), transcripts::with_usage(line, 2));
        let usage = |l: &str| match record::parse(l.as_bytes()) {
            Some(Record::Usage(u)) => u,
            other => panic!("not a usage record: {other:?}"),
        };
        let (a, b) = (usage(&u1), usage(&u2));
        assert_eq!((a.session.as_str(), a.model.as_str()), ("s1", "claude-opus-5-5"));
        assert!(a.tokens.output > 0 && a.tokens.cache_read > 0);
        assert_ne!(a.message_id, b.message_id);
        assert_ne!(a.request_id, b.request_id);
        let user = r#"{"type":"user","message":{"role":"user","content":"x"}}"#;
        assert_eq!(transcripts::with_usage(user, 3), user);
    }

    /// A turn of S seconds: work, the last call answered with an end_turn at S − 3, idle, then a
    /// prompt at S. With no `--turn-every`, always working.
    #[test]
    fn a_turn_works_ends_idles_and_is_prompted_again() {
        use transcripts::{Turn, turn};
        let phases: Vec<_> = (0..62).map(|t| turn(t, Some(60))).collect();
        assert_eq!(phases[0], Turn::Working, "the first turn needs no prompt");
        assert!(phases[1..57].iter().all(|p| *p == Turn::Working));
        assert_eq!(&phases[57..62], [Turn::Ends, Turn::Idle, Turn::Idle, Turn::Prompt, Turn::Working]);
        assert!((0..500).all(|t| turn(t, None) == Turn::Working));
    }

    /// On the terminal, the same turn: its last 3 s (36 frames) idle, Claude Code's idle title and
    /// the cursor shown once, then nothing; the next turn starts with its spinner title.
    #[test]
    fn a_turns_idle_end_shows_the_idle_title_once_then_nothing() {
        let mut g = Gen::new(Mode::ClaudeTranscripts, 0).with_turns(Some(6));
        let f: Vec<String> = (0..80)
            .map(|_| {
                let mut b = Vec::new();
                g.next_frame(&mut b);
                String::from_utf8(b).unwrap()
            })
            .collect();
        assert!(f[35].contains("Working…"), "working until 3 s before the end");
        assert!(f[36].starts_with("\x1b]0;✳") && f[36].ends_with("\x1b[?25h"), "{:?}", f[36]);
        assert!(f[37..72].iter().all(String::is_empty));
        assert!(f[72].starts_with("\x1b]0;◐") || f[72].starts_with("\x1b]0;◑"), "{:?}", f[72]);
        assert!(f[72].contains("Working…"));
        // Without turns, the stream is claude-transcripts' as before.
        assert_eq!(frames(Mode::ClaudeTranscripts, 0, 80).iter().filter(|x| x.is_empty()).count(), 0);
    }

    /// `--idle-after S` (X2, C13, V6's fixture): S seconds of work, then the turn's idle end once
    /// on the terminal and nothing after it, the stand-in parked; on disk, an end at S and nothing
    /// from S + 1 on. Only for claude-transcripts, and not with `--turn-every`.
    #[test]
    fn idle_after_works_once_then_waits_at_its_prompt_for_good() {
        let mut g = Gen::new(Mode::ClaudeTranscripts, 0).with_idle_after(Some(2));
        let f: Vec<String> = (0..60)
            .map(|_| {
                let mut b = Vec::new();
                g.next_frame(&mut b);
                String::from_utf8(b).unwrap()
            })
            .collect();
        assert!(f[..24].iter().all(|x| x.contains("Working…")), "2 s of work");
        assert!(f[24].starts_with("\x1b]0;✳") && f[24].ends_with("\x1b[?25h"), "{:?}", f[24]);
        assert!(f[25..].iter().all(String::is_empty), "nothing after its end");
        assert!(g.parked());
        let mut fresh = Gen::new(Mode::ClaudeTranscripts, 0).with_idle_after(Some(2));
        assert!(!fresh.parked());
        (0..25).for_each(|_| fresh.next_frame(&mut Vec::new()));
        assert!(fresh.parked(), "parked once its end is drawn");
        assert!(!Gen::new(Mode::ClaudeTranscripts, 0).parked());

        use transcripts::{Turn, phase_of};
        let load = Load { idle_after: Some(5), ..Load::default() };
        let phases: Vec<_> = (0..9).map(|t| phase_of(t, &load)).collect();
        assert_eq!(phases, [Turn::Working, Turn::Working, Turn::Working, Turn::Working, Turn::Working, Turn::Ends, Turn::Parked, Turn::Parked, Turn::Parked]);
        assert_eq!(phase_of(0, &Load { idle_after: Some(0), ..Load::default() }), Turn::Ends, "idle at once");
        let turns = Load { turn_every: Some(60), ..Load::default() };
        assert!((0..200).all(|t| phase_of(t, &turns) == transcripts::turn(t, Some(60))), "without it, --turn-every's turns");

        assert_eq!(parse_args(&s(&["claude-transcripts", "--idle-after", "10"])).unwrap().load.idle_after, Some(10));
        assert!(parse_args(&s(&["claude-signals", "--idle-after", "10"])).is_err());
        assert!(parse_args(&s(&["claude-transcripts", "--idle-after", "10", "--turn-every", "60"])).is_err());
        assert!(parse_args(&s(&["claude-transcripts", "--idle-after"])).is_err());
    }

    /// `--prefill-mib N` (V6's fixture): the transcript at least N MiB before the first call, every
    /// line a record, each Edit naming one of the 200 dirty files of review_load.py's fixture.
    #[test]
    fn prefill_fills_the_transcript_with_calls_on_the_fixtures_dirty_files() {
        use transcripts::{PREFILL_FILES, prefill, prefill_file};
        let dir = tempfile::tempdir().unwrap();
        let lead = dir.path().join("lead.jsonl");
        let calls = prefill(&lead, "s1", r"C:\fx\large", 1);
        let text = std::fs::read_to_string(&lead).unwrap();
        assert!(text.len() as u64 >= 1024 * 1024 && (text.len() as u64) < 1024 * 1024 + 20_000, "{}", text.len());
        let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).expect("a record")).collect();
        assert_eq!(lines.len() as u64, 2 * calls);
        let edits: std::collections::HashSet<String> = lines
            .iter()
            .filter(|r| r["message"]["content"][0]["name"] == "Edit")
            .map(|r| r["message"]["content"][0]["input"]["file_path"].as_str().unwrap().to_owned())
            .collect();
        assert!(edits.iter().all(|p| p.starts_with(r"C:\fx\large\src\d")), "{edits:?}");
        assert_eq!(prefill_file(r"C:\fx\large\", 0), r"C:\fx\large\src\d0\f0.rs");
        assert_eq!(prefill_file(r"C:\fx\large", 199), r"C:\fx\large\src\d1\f99.rs");
        assert_eq!(prefill_file(r"C:\fx\large", PREFILL_FILES), prefill_file(r"C:\fx\large", 0));
        assert_eq!(parse_args(&s(&["claude-transcripts", "--prefill-mib", "64"])).unwrap().load.prefill_mib, Some(64));
        assert!(parse_args(&s(&["claude-transcripts", "--prefill-mib", "0"])).is_err());
        assert!(parse_args(&s(&["claude-transcripts", "--prefill-mib", "100000"])).is_err());
        assert!(parse_args(&s(&["flood", "--prefill-mib", "1"])).is_err());
    }
}
