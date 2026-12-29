//! Keystroke → echo latency through a running supervisor (Task 12).
//!
//! Connects to the supervisor of a state directory as a native client (as the webview does: one
//! WebSocket, every tab attached on it), opens a visible session running `cmd.exe`, and types into
//! it one key at a time. A sample is the time from just before the `input` message is written to
//! the socket until the first output frame of that session that shows the key as text has been
//! read: client → supervisor → ConPTY → conhost's line editor echo → PTY reader → coalescer →
//! client. `cmd.exe`'s cooked-mode echo is done by conhost itself, so no shell (PSReadLine) work
//! is in the number.
//!
//! Scenarios (each measures the idle case first, then adds hidden sessions on the same
//! connection; hidden output is read and counted but not looked at):
//!   flood   8 claude-like + 1 flood hidden (the plan's budget scenario)
//!   agents  20 sessions in all, 1 visible: 3 claude-like, 8 light, the rest idle shells
//!   all     flood, then agents
//!   idle    the idle case only
//!   switch  a busy tab is shown after it was overrun while hidden: does it stream again? Not an
//!           echo measurement. One hidden session writes an 8 MiB burst (which a client slower
//!           than it falls behind on: `--consume-mibps`), then 384 KiB/s, too much to count as
//!           quiet, so it stays overrun while hidden. The client then shows it (`focus`) and
//!           counts its resyncs: the gate is exactly one (its replay), then live output at about
//!           its rate. Run it with `--consume-mibps 2`.
//!
//! `--fill-lines N` (flood and agents): every hidden session first writes N flood lines
//! (`kaava-loadgen flood --frames N`), so that each holds a full history (gate G5 of
//! docs/plans/2026-11-23-headless-vt.md: 20 sessions with 10 000 lines).
//!
//! `--consume-mibps X` and `--frame-cost-us N` model a UI that parses at most X MiB/s and spends
//! N µs on each WebSocket message (xterm.js and the message event on the webview's main thread):
//! after each output frame the client spins for `N µs + len / X`, so the socket is not read
//! meanwhile and output backs up in the supervisor exactly as it would behind a busy webview.
//! That is what exercises the per-connection output cap and the resync (Task 8). Unset, the
//! client reads as fast as it can.
//!
//! Like the UI, the client sends `focus` for the visible session when the supervisor supports it;
//! `--no-focus` measures a client that does not.
//!
//! Gates: the idle case, echo p95 ≤ 1 ms and p99 ≤ 5 ms (quiet output is never held for the
//! supervisor's coalescing timer); `flood`, the plan's budget, p95 ≤ 15 ms and p99 ≤ 50 ms.
//!
//! Integrity: timestamps are `std::time::Instant` (QueryPerformanceCounter); the input messages
//! are serialized before the loop, nothing is printed or collected per sample except the
//! latency into a preallocated vector, and output frames are scanned in place. Exit code: 0 when
//! every gate passes, 1 when one fails, 2 on error.
use std::{
    io,
    net::TcpStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionId, decode_output, endpoint};
use tokio_tungstenite::tungstenite::{self, Message, Utf8Bytes, WebSocket};

// ---------------------------------------------------------------------------------------------
// Statistics and gates (pure).

/// The nearest-rank percentile of an ascending slice: the smallest sample with at least `pct`
/// percent of the samples at or below it. Integer arithmetic, so p95 of 100 samples is the 95th.
fn percentile(sorted: &[u64], pct: u64) -> u64 {
    assert!(!sorted.is_empty() && pct <= 100);
    let n = sorted.len() as u64;
    let rank = (pct * n).div_ceil(100).max(1);
    sorted[(rank - 1) as usize]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Summary {
    n: usize,
    p50: u64,
    p95: u64,
    p99: u64,
    max: u64,
}

impl Summary {
    /// Sorts `samples` (nanoseconds) in place. `None` if there are none.
    fn of(samples: &mut [u64]) -> Option<Self> {
        if samples.is_empty() {
            return None;
        }
        samples.sort_unstable();
        Some(Self {
            n: samples.len(),
            p50: percentile(samples, 50),
            p95: percentile(samples, 95),
            p99: percentile(samples, 99),
            max: percentile(samples, 100),
        })
    }
}

/// The plan's proposed echo budget ("Performance principles"): with 8 claude-like sessions and
/// 1 flood running and one visible tab, echo p95 ≤ 15 ms and p99 ≤ 50 ms.
const BUDGET_P95: Duration = Duration::from_millis(15);
const BUDGET_P99: Duration = Duration::from_millis(50);
/// The idle gate: a keystroke echo in a quiet session is sent at once, never held for a timer.
/// The supervisor merges output that arrives back to back for up to a millisecond
/// (`COALESCE_WINDOW`); an echo held for that would put p95 above this.
const IDLE_P95: Duration = Duration::from_millis(1);
const IDLE_P99: Duration = Duration::from_millis(5);

/// What a measurement is held to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// The plan's budget, shown but not enforced.
    Shown,
    /// The plan's budget, enforced.
    Budget,
    /// The idle gate, enforced.
    Idle,
}

impl Gate {
    /// (p95, p99) limits.
    fn limits(self) -> (Duration, Duration) {
        match self {
            Gate::Idle => (IDLE_P95, IDLE_P99),
            Gate::Shown | Gate::Budget => (BUDGET_P95, BUDGET_P99),
        }
    }
}

/// (p95 within the limits, p99 within them). A value equal to a limit is within it.
fn within_budget(s: &Summary, (p95, p99): (Duration, Duration)) -> (bool, bool) {
    (s.p95 <= p95.as_nanos() as u64, s.p99 <= p99.as_nanos() as u64)
}

// ---------------------------------------------------------------------------------------------
// Terminal stream scanning (pure).

/// Finds the printable text in a VT stream, skipping control characters and escape sequences
/// (CSI, OSC, DCS/SOS/PM/APC, two-byte and nF escapes), across frame boundaries. A key's echo must
/// be found as text: a cursor-visibility toggle (`ESC[?25h`) or an SGR (`ESC[0m`) also contains
/// letters, and matching those would time an echo that has not happened.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Scan {
    #[default]
    Ground,
    Esc,
    /// ESC followed by intermediate bytes (0x20–0x2F).
    EscInter,
    Csi,
    /// OSC, DCS, SOS, PM or APC: ends at BEL or ST (ESC \).
    Str,
    StrEsc,
}

impl Scan {
    fn feed(&mut self, data: &[u8], mut text: impl FnMut(u8)) {
        for &b in data {
            *self = match (*self, b) {
                (Scan::Str, 0x07) => Scan::Ground,
                (Scan::Str, 0x1b) => Scan::StrEsc,
                (Scan::Str, _) => Scan::Str,
                (Scan::StrEsc, b'\\') => Scan::Ground,
                (_, 0x1b) => Scan::Esc,
                (Scan::StrEsc, _) => Scan::Str,
                (Scan::Esc, b'[') => Scan::Csi,
                (Scan::Esc, b']' | b'P' | b'X' | b'^' | b'_') => Scan::Str,
                (Scan::Esc | Scan::EscInter, 0x20..=0x2f) => Scan::EscInter,
                (Scan::Esc | Scan::EscInter, _) => Scan::Ground,
                (Scan::Csi, 0x40..=0x7e) => Scan::Ground,
                (Scan::Csi, _) => Scan::Csi,
                (Scan::Ground, 0x00..=0x1f | 0x7f) => Scan::Ground,
                (Scan::Ground, _) => {
                    text(b);
                    Scan::Ground
                }
            };
        }
    }
}

/// Watches a session's text for `needle` with bounded memory (setup only).
#[derive(Debug)]
struct Watch {
    needle: &'static [u8],
    tail: Vec<u8>,
    found: bool,
}

impl Watch {
    fn new(needle: &'static [u8]) -> Self {
        Self { needle, tail: Vec::with_capacity(needle.len()), found: false }
    }

    fn push(&mut self, b: u8) {
        if self.found {
            return;
        }
        if self.tail.len() == self.needle.len() {
            self.tail.remove(0);
        }
        self.tail.push(b);
        self.found = self.tail == self.needle;
    }
}

/// The keys typed on one line of `cmd.exe`: 40 distinct characters, then Esc clears the line. A
/// late repaint of the line can only show keys typed before, never the one being timed.
const KEYS: &[u8; 40] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMN";

/// `cmd.exe`'s prompt in the echo session: no letters, so it can never be mistaken for an echo.
const ECHO_PROMPT: &[u8] = b"=>";

/// The simulated UI: how long it is busy with one output frame of `len` bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Consumer {
    bytes_per_sec: Option<f64>,
    per_frame: Duration,
}

impl Consumer {
    fn cost(&self, len: usize) -> Duration {
        self.per_frame + self.bytes_per_sec.map_or(Duration::ZERO, |r| Duration::from_secs_f64(len as f64 / r))
    }
}

/// A PowerShell single-quoted string literal.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

// ---------------------------------------------------------------------------------------------
// Arguments.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Idle,
    Flood,
    Agents,
    All,
    Switch,
}

#[derive(Debug, Clone, PartialEq)]
struct Args {
    state_dir: Option<PathBuf>,
    scenario: Scenario,
    samples: usize,
    gap: Duration,
    consume_mibps: Option<f64>,
    frame_cost: Duration,
    claude_like: usize,
    floods: usize,
    agents: usize,
    agents_claude_like: usize,
    agents_light: usize,
    settle: Duration,
    hold: Duration,
    seed: u64,
    loadgen: Option<PathBuf>,
    /// The loadgen mode of the Claude-like sessions (`--claude-mode`): `claude-signals` adds
    /// Claude Code's title and cursor signals.
    claude_mode: &'static str,
    keep: bool,
    trace: bool,
    /// Do not send `focus` for the visible session (a client that predates it).
    no_focus: bool,
    /// `switch`: the busy tab's burst, then its rate, and how long it is watched once shown.
    switch_burst_kib: u64,
    switch_kibps: u64,
    switch_secs: Duration,
    /// Lines each hidden session writes before its load (`--fill-lines`).
    fill_lines: u64,
    /// `flood`: a Peek open on each flood tab, at 4 fps, on this connection (`--peek`; the Spy
    /// plan's gate A9).
    peek: bool,
}

impl Default for Args {
    fn default() -> Self {
        Self {
            state_dir: None,
            scenario: Scenario::Flood,
            samples: 300,
            gap: Duration::from_millis(30),
            consume_mibps: None,
            frame_cost: Duration::ZERO,
            claude_like: 8,
            floods: 1,
            agents: 20,
            agents_claude_like: 3,
            agents_light: 8,
            settle: Duration::from_secs(3),
            hold: Duration::ZERO,
            seed: 1,
            loadgen: None,
            claude_mode: "claude-like",
            keep: false,
            trace: false,
            no_focus: false,
            switch_burst_kib: 8192,
            switch_kibps: 384,
            switch_secs: Duration::from_secs(10),
            fill_lines: 0,
            peek: false,
        }
    }
}

const USAGE: &str = "usage: kaava-echo-bench [--scenario idle|flood|agents|all|switch] [--state-dir DIR] [--samples N]
  [--gap-ms N] [--consume-mibps X] [--frame-cost-us N] [--claude-like N] [--floods N] [--agents N]
  [--agents-claude-like N] [--agents-light N] [--settle-secs N] [--hold-secs N] [--seed N]
  [--switch-burst-kib N] [--switch-kibps N] [--switch-secs N] [--fill-lines N]
  [--loadgen PATH] [--claude-mode claude-like|claude-signals] [--keep] [--trace] [--no-focus] [--peek]";

fn parse_args(argv: &[String]) -> Result<Args> {
    fn num<T: std::str::FromStr>(flag: &str, v: Option<&String>) -> Result<T> {
        let v = v.ok_or_else(|| anyhow!("{flag} needs a value"))?;
        v.parse().map_err(|_| anyhow!("bad value for {flag}: {v:?}"))
    }
    let mut a = Args::default();
    let mut it = argv.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--scenario" => {
                a.scenario = match it.next().map(String::as_str) {
                    Some("idle") => Scenario::Idle,
                    Some("flood") => Scenario::Flood,
                    Some("agents") => Scenario::Agents,
                    Some("all") => Scenario::All,
                    Some("switch") => Scenario::Switch,
                    other => bail!("bad --scenario {other:?}"),
                }
            }
            "--state-dir" => a.state_dir = Some(PathBuf::from(it.next().ok_or_else(|| anyhow!("--state-dir needs a value"))?)),
            "--loadgen" => a.loadgen = Some(PathBuf::from(it.next().ok_or_else(|| anyhow!("--loadgen needs a value"))?)),
            "--claude-mode" => {
                a.claude_mode = match it.next().map(String::as_str) {
                    Some("claude-like") => "claude-like",
                    Some("claude-signals") => "claude-signals",
                    other => bail!("bad --claude-mode {other:?}"),
                }
            }
            "--samples" => a.samples = num(flag, it.next())?,
            "--gap-ms" => a.gap = Duration::from_millis(num(flag, it.next())?),
            "--consume-mibps" => {
                let x: f64 = num(flag, it.next())?;
                if !(x > 0.0 && x.is_finite()) {
                    bail!("--consume-mibps must be positive");
                }
                a.consume_mibps = Some(x);
            }
            "--frame-cost-us" => a.frame_cost = Duration::from_micros(num(flag, it.next())?),
            "--claude-like" => a.claude_like = num(flag, it.next())?,
            "--floods" => a.floods = num(flag, it.next())?,
            "--agents" => a.agents = num(flag, it.next())?,
            "--agents-claude-like" => a.agents_claude_like = num(flag, it.next())?,
            "--agents-light" => a.agents_light = num(flag, it.next())?,
            "--settle-secs" => a.settle = Duration::from_secs(num(flag, it.next())?),
            "--hold-secs" => a.hold = Duration::from_secs(num(flag, it.next())?),
            "--seed" => a.seed = num(flag, it.next())?,
            "--keep" => a.keep = true,
            "--trace" => a.trace = true,
            "--no-focus" => a.no_focus = true,
            "--switch-burst-kib" => a.switch_burst_kib = num(flag, it.next())?,
            "--switch-kibps" => a.switch_kibps = num(flag, it.next())?,
            "--switch-secs" => a.switch_secs = Duration::from_secs(num(flag, it.next())?),
            "--fill-lines" => a.fill_lines = num(flag, it.next())?,
            "--peek" => a.peek = true,
            other => bail!("unknown argument {other:?}"),
        }
    }
    if a.samples == 0 {
        bail!("--samples must be at least 1");
    }
    if a.agents == 0 || a.agents_claude_like + a.agents_light > a.agents - 1 {
        bail!("--agents counts the visible session too: it must exceed --agents-claude-like + --agents-light");
    }
    Ok(a)
}

// ---------------------------------------------------------------------------------------------
// The client.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Echo,
    Idle,
    Load(&'static str),
}

struct Sess {
    id: SessionId,
    role: Role,
    bytes: u64,
    frames: u64,
    /// `Attached` messages received: the first answers our attach, every later one is a resync.
    attached: u32,
    /// The next output frame is the replay of the latest `Attached`.
    replay_next: bool,
    /// The latest replay: its bytes and when it was read; then the live output read after it.
    replay: Option<(u64, Instant)>,
    after_replay: u64,
    exited: bool,
    scan: Scan,
    watch: Option<Watch>,
    /// `--peek`: a Peek is open on it, and the `peek` frames received for it (gate A8's counter,
    /// as a client sees it).
    peeked: bool,
    peek_frames: u64,
}

struct Bench {
    ws: WebSocket<TcpStream>,
    /// What the supervisor's `welcome` says it understands.
    features: Vec<String>,
    timeout_set: Option<Duration>,
    /// Simulated consumer, and when it is next free.
    consumer: Consumer,
    busy_until: Instant,
    sessions: Vec<Sess>,
    spawned: Vec<SessionId>,
    errors: Vec<String>,
    /// `--trace`: a copy of each frame an echo was found in (off by default: it allocates).
    trace: Option<Vec<Vec<u8>>>,
}

/// One scenario's result.
struct RoleStat {
    label: &'static str,
    sessions: usize,
    bytes: u64,
    frames: u64,
    resyncs: u32,
}

struct Measured {
    name: &'static str,
    detail: String,
    echo: Summary,
    window: Duration,
    /// By role, during the window: sessions, output bytes received, resyncs. The visible session
    /// is first.
    roles: Vec<RoleStat>,
    client_cpu: f64,
    gate: Gate,
    /// `--peek`: the peeks open during the window and the frames they received.
    peeks: Option<(usize, u64)>,
}

fn text_msg(m: &ClientMsg) -> Utf8Bytes {
    serde_json::to_string(m).expect("ClientMsg serializes").into()
}

impl Bench {
    fn connect(port: u16, token: &str, consumer: Consumer, trace: bool) -> Result<Self> {
        let stream = TcpStream::connect(("127.0.0.1", port)).context("connecting to the supervisor")?;
        // Chromium (the webview) sets TCP_NODELAY on its sockets; so does the supervisor.
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        let (ws, _) = tungstenite::client(format!("ws://127.0.0.1:{port}"), stream).map_err(|e| anyhow!("WebSocket handshake failed: {e}"))?;
        let mut b = Self {
            ws,
            features: Vec::new(),
            timeout_set: None,
            consumer,
            busy_until: Instant::now(),
            sessions: Vec::new(),
            spawned: Vec::new(),
            errors: Vec::new(),
            trace: trace.then(Vec::new),
        };
        b.send(text_msg(&ClientMsg::Hello { token: token.into(), role: None }))?;
        match b.ws.read()? {
            Message::Text(t) => match serde_json::from_str(t.as_str()) {
                Ok(ServerMsg::Welcome { features, .. }) => {
                    b.features = features;
                    Ok(b)
                }
                _ => bail!("supervisor did not welcome the endpoint's token: {t:?}"),
            },
            other => bail!("supervisor did not welcome the endpoint's token: {other:?}"),
        }
    }

    fn send(&mut self, t: Utf8Bytes) -> Result<()> {
        self.ws.send(Message::Text(t)).context("sending to the supervisor")
    }

    /// The next message, or `None` once `until` has passed.
    fn read_until(&mut self, until: Instant) -> Result<Option<Message>> {
        let now = Instant::now();
        if now >= until {
            return Ok(None);
        }
        // Whole milliseconds (the socket's resolution), changed only when it differs.
        let ms = Duration::from_millis(((until - now).as_micros().div_ceil(1000) as u64).max(1));
        if self.timeout_set != Some(ms) {
            self.ws.get_mut().set_read_timeout(Some(ms))?;
            self.timeout_set = Some(ms);
        }
        match self.ws.read() {
            Ok(m) => Ok(Some(m)),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(anyhow!("reading from the supervisor: {e}")),
        }
    }

    /// Reads until `until`, or until session `want.0` shows key `want.1` as text; then returns
    /// when that frame was read.
    fn pump(&mut self, until: Instant, want: Option<(SessionId, u8)>) -> Result<Option<Instant>> {
        loop {
            let Some(msg) = self.read_until(until)? else {
                if Instant::now() >= until {
                    return Ok(None);
                }
                continue;
            };
            match msg {
                Message::Binary(b) => {
                    let at = Instant::now();
                    let (id, data) = decode_output(&b).ok_or_else(|| anyhow!("malformed output frame"))?;
                    let mut hit = false;
                    if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                        s.bytes += data.len() as u64;
                        s.frames += 1;
                        if std::mem::take(&mut s.replay_next) {
                            s.replay = Some((data.len() as u64, at));
                        } else {
                            s.after_replay += data.len() as u64;
                        }
                        let key = want.filter(|w| w.0 == id).map(|w| w.1);
                        let Sess { scan, watch, .. } = s;
                        scan.feed(data, |c| {
                            hit |= Some(c) == key;
                            if let Some(w) = watch {
                                w.push(c);
                            }
                        });
                    }
                    let cost = self.consumer.cost(data.len());
                    if !cost.is_zero() {
                        // A single-threaded consumer: busy with this frame, not reading the socket
                        // meanwhile.
                        self.busy_until = self.busy_until.max(at) + cost;
                        while Instant::now() < self.busy_until {
                            std::hint::spin_loop();
                        }
                    }
                    if hit {
                        if let Some(t) = &mut self.trace {
                            t.push(data.to_vec());
                        }
                        return Ok(Some(at));
                    }
                }
                Message::Text(t) => match serde_json::from_str::<ServerMsg>(t.as_str())? {
                    ServerMsg::Spawned { session } => self.spawned.push(session.session_id),
                    ServerMsg::Attached { session, .. } => {
                        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == session.session_id) {
                            s.attached += 1;
                            (s.replay_next, s.replay, s.after_replay) = (true, None, 0);
                        }
                    }
                    ServerMsg::Exited { session_id, .. } => {
                        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == session_id) {
                            s.exited = true;
                        }
                    }
                    ServerMsg::Error { message } => self.errors.push(message),
                    ServerMsg::Welcome { .. } | ServerMsg::Sessions { .. } | ServerMsg::Kitty { .. } | ServerMsg::Activity { .. } | ServerMsg::Signals { .. } | ServerMsg::State { .. } | ServerMsg::Flushed | ServerMsg::Cleared { .. } | ServerMsg::Link { .. } | ServerMsg::ResumeReady { .. } | ServerMsg::ResumeRefused { .. } | ServerMsg::Resumed { .. } | ServerMsg::Brief { .. } | ServerMsg::WorktreeIgnore { .. } | ServerMsg::TaskStarted { .. } | ServerMsg::TaskLooked { .. } | ServerMsg::TaskBrought { .. } | ServerMsg::TaskIgnored { .. } | ServerMsg::Saving { .. } | ServerMsg::TaskRemoved { .. } | ServerMsg::Conversations { .. } => {}
                    // The Spy (its plan, Task 4).
                    ServerMsg::Spy { .. } | ServerMsg::Spies { .. } | ServerMsg::SpyDetail { .. } => {}
                    // Repo watching (FEATURE_REPO).
                    ServerMsg::Repo { .. } => {}
                    // The bench sends no `request`.
                    ServerMsg::Answer { .. } | ServerMsg::Talk { .. } | ServerMsg::SentTalk { .. } | ServerMsg::PhotoKept { .. } | ServerMsg::TalkStep { .. } | ServerMsg::ShellCommands { .. } | ServerMsg::TaskSeen { .. } | ServerMsg::Work { .. } | ServerMsg::TaskGiven { .. } | ServerMsg::TaskAsked { .. } | ServerMsg::DuoStarted { .. } | ServerMsg::DuoAsked { .. } | ServerMsg::DuoStopAsked { .. } | ServerMsg::RemoteInputOk { .. } | ServerMsg::Card(_) | ServerMsg::RemoteLog { .. } | ServerMsg::RemoteDid(_) | ServerMsg::RemoteInputRefused { .. } | ServerMsg::View(_) | ServerMsg::ViewRefused { .. } | ServerMsg::Sized { .. } | ServerMsg::SizeRefused { .. } | ServerMsg::PcUse { .. } | ServerMsg::Workspace(_) | ServerMsg::TabState { .. } | ServerMsg::LastAnswer { .. } | ServerMsg::RemoteStarted { .. } | ServerMsg::RemoteStartRefused { .. } | ServerMsg::RemoteClosed { .. } | ServerMsg::RemoteUnlocked { .. } | ServerMsg::RemoteLocked { .. } | ServerMsg::RemotePinRefused { .. } | ServerMsg::LinksTold | ServerMsg::RemotePhones { .. } | ServerMsg::RemoteOff => {}
                    ServerMsg::Review { .. } | ServerMsg::Reviewed { .. } | ServerMsg::ReviewMark { .. } => {}
                    // The collision radar (FEATURE_COLLISIONS).
                    ServerMsg::Collision { .. } | ServerMsg::CollisionCleared { .. } | ServerMsg::TouchedFiles { .. } => {}
                    // Peek (FEATURE_PEEK).
                    ServerMsg::Peek { session_id, .. } => {
                        if let Some(s) = self.sessions.iter_mut().find(|s| s.id == session_id) {
                            s.peek_frames += 1;
                        }
                    }
                    // The composer (the controller plan, M1.1).
                    ServerMsg::Receipt { .. } => {}
                    // The timeline (FEATURE_TIMELINE).
                    ServerMsg::Timeline { .. } | ServerMsg::TimelineEvent { .. } | ServerMsg::TimelineAt { .. } => {}
                    // The quota forecaster.
                    ServerMsg::Usage { .. } | ServerMsg::StatuslineSnippet { .. } => {}
                    // The Build Map's plan (the controller plan, M1.5).
                    ServerMsg::Plan { .. } | ServerMsg::PlanVersion { .. } => {}
                    // The Build Map's timeline and a task's files (the controller plan, M2.6, M2.7).
                    ServerMsg::PlanHistory { .. } | ServerMsg::PlanTaskFiles { .. } => {}
                    // A project folder's planning files (planning presets for an existing project).
                    ServerMsg::PlanSurvey { .. } => {}
                    // The radar's actions (its plan, Task 6).
                    ServerMsg::Interrupted { .. } | ServerMsg::InterruptRefused { .. } => {}
                    // The radar's Isolate (its plan, Task 7).
                    ServerMsg::IsolatePlan { .. } | ServerMsg::IsolateRefused { .. } | ServerMsg::Isolated { .. } | ServerMsg::IsolatePending { .. } => {}
                    // The timelines' switches (the review cards plan, RV10).
                    ServerMsg::TimelineKeeps { .. } => {}
                    // Project binders (their plan, §4): never asked for here.
                    ServerMsg::Binders { .. }
                    | ServerMsg::Membership { .. }
                    | ServerMsg::BinderSaved { .. }
                    | ServerMsg::BinderRefused { .. }
                    | ServerMsg::BinderState { .. }
                    | ServerMsg::BinderClosed { .. }
                    | ServerMsg::BinderForgotten { .. }
                    | ServerMsg::Worktrees { .. }
                    | ServerMsg::Profiles { .. }
                    | ServerMsg::ProfileSaved { .. }
                    | ServerMsg::ProfileRefused { .. }
                    | ServerMsg::SecretSaved { .. }
                    | ServerMsg::ProfileTemplates { .. }
                    | ServerMsg::ProfileFolderMade { .. }
                    | ServerMsg::ShellSuggestions { .. }
                    | ServerMsg::AcpSessions { .. }
                    | ServerMsg::AcpSession { .. }
                    | ServerMsg::AcpRefused { .. }
                    | ServerMsg::AcpEvents { .. }
                    | ServerMsg::AcpReceipt { .. }
                    | ServerMsg::AcpAnswered { .. }
                    | ServerMsg::AcpAnswerRefused { .. }
                    | ServerMsg::AcpActRefused { .. }
                    | ServerMsg::AcpConversations { .. }
                    | ServerMsg::ProjectModels { .. }
                    | ServerMsg::ProjectModelRefused { .. }
                    | ServerMsg::ClaudeSettingPreview { .. }
                    | ServerMsg::ClaudeSettingWritten { .. }
                    | ServerMsg::AgentFiles { .. }
                    | ServerMsg::AgentFilesPreview { .. }
                    | ServerMsg::AgentFilesRefused { .. }
                    | ServerMsg::OsNotify { .. }
                    | ServerMsg::NotifyOpen { .. }
                    | ServerMsg::Cos { .. }
                    | ServerMsg::QuestionsReply { .. }
                    | ServerMsg::SpawnFacts { .. }
                    | ServerMsg::AgentTeams { .. }
                    | ServerMsg::InboxStaged { .. }
                    | ServerMsg::InboxState { .. }
                    | ServerMsg::Image { .. }
                    | ServerMsg::Captured { .. }
                    | ServerMsg::ProjectCreated { .. }
                    | ServerMsg::ProjectCreateRefused { .. }
                    | ServerMsg::PlanFound { .. }
                    | ServerMsg::Agents { .. }
                    // Push channels and the trigger feed (the phone companion plan, Part 1).
                    | ServerMsg::Trigger { .. }
                    | ServerMsg::PushChannels { .. }
                    | ServerMsg::PushRefused { .. }
                    | ServerMsg::ReviewRefused { .. }
                    | ServerMsg::RemoteLink { .. }
                    | ServerMsg::Hook { .. }
                    | ServerMsg::AgentReport(_)
                    | ServerMsg::AskDetail { .. }
                    | ServerMsg::HooksStatus(_)
                    | ServerMsg::HooksTest(_)
                    | ServerMsg::Mission(_)
                    | ServerMsg::MissionGone { .. }
                    // Start from phone (the phone companion plan).
                    | ServerMsg::StartOptions(_)
                    | ServerMsg::PhoneStarted { .. }
                    | ServerMsg::StartRefused { .. }
                    // Playbooks and their runs (the controller plan, M2.2).
                    | ServerMsg::Playbooks { .. }
                    | ServerMsg::PlaybookRefused { .. }
                    | ServerMsg::RunPlan { .. }
                    | ServerMsg::Run { .. }
                    | ServerMsg::RunEnded { .. }
                    | ServerMsg::RunRefused { .. }
                    | ServerMsg::PlaybookReply { .. }
                    | ServerMsg::TeamReply { .. }
                    | ServerMsg::PhoneDevices { .. }
                    | ServerMsg::PairOffer { .. }
                    | ServerMsg::PairPending { .. }
                    | ServerMsg::PairEnded { .. }
                    | ServerMsg::PairRefused { .. }
                    | ServerMsg::PhoneServe { .. }
                    | ServerMsg::PhonePush(_) => {}
                },
                Message::Close(_) => bail!("the supervisor closed the connection"),
                _ => {}
            }
        }
    }

    /// Reads until `done` holds, failing after `limit` or on a supervisor error.
    fn wait_for(&mut self, limit: Duration, what: &str, done: impl Fn(&Self) -> bool) -> Result<()> {
        let deadline = Instant::now() + limit;
        let errors = self.errors.len();
        while !done(self) {
            if let Some(e) = self.errors.get(errors) {
                bail!("supervisor error while waiting for {what}: {e}");
            }
            if Instant::now() >= deadline {
                bail!("timed out after {limit:?} waiting for {what}");
            }
            self.pump(Instant::now() + Duration::from_millis(50), None)?;
        }
        Ok(())
    }

    /// Reads until session `idx` has sent nothing for `quiet`.
    fn settle(&mut self, idx: usize, quiet: Duration, limit: Duration) -> Result<()> {
        let deadline = Instant::now() + limit;
        loop {
            let before = self.sessions[idx].bytes;
            self.pump(Instant::now() + quiet, None)?;
            if self.sessions[idx].bytes == before {
                return Ok(());
            }
            if Instant::now() >= deadline {
                bail!("session {} did not go quiet within {limit:?}", self.sessions[idx].id);
            }
        }
    }

    /// Spawns a PowerShell session, attaches to it, and types `command` (if any) into it.
    fn spawn(&mut self, role: Role, command: Option<String>, watch: &'static [u8]) -> Result<usize> {
        self.spawned.clear();
        self.send(text_msg(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 120, rows: 30, profile: None, command: None }))?;
        self.wait_for(Duration::from_secs(30), "a spawned session", |b| !b.spawned.is_empty())?;
        let id = self.spawned[0];
        self.sessions.push(Sess {
            id,
            role,
            bytes: 0,
            frames: 0,
            attached: 0,
            replay_next: false,
            replay: None,
            after_replay: 0,
            exited: false,
            scan: Scan::default(),
            watch: Some(Watch::new(watch)),
            peeked: false,
            peek_frames: 0,
        });
        let idx = self.sessions.len() - 1;
        self.send(text_msg(&ClientMsg::Attach { session_id: id }))?;
        self.wait_for(Duration::from_secs(30), "attached", |b| b.sessions[idx].attached > 0)?;
        if let Some(c) = command {
            // Typed before PowerShell is ready: the console keeps it until PowerShell reads input.
            self.send(text_msg(&ClientMsg::Input { session_id: id, data: format!("{c}\r") }))?;
        }
        Ok(idx)
    }

    /// Waits until every session's watched text has shown, then stops watching.
    fn wait_ready(&mut self) -> Result<()> {
        let ready = |s: &Sess| s.watch.as_ref().is_none_or(|w| w.found);
        if let Err(e) = self.wait_for(Duration::from_secs(60), "sessions to start", |b| b.sessions.iter().all(ready)) {
            let waiting: Vec<String> =
                self.sessions.iter().filter(|s| !ready(s)).map(|s| format!("session {} ({:?}, {} bytes so far)", s.id, s.role, s.bytes)).collect();
            bail!("{e:#}; still waiting for {}", waiting.join(", "));
        }
        for s in &mut self.sessions {
            s.watch = None;
        }
        Ok(())
    }

    /// Types keys into the echo session and times each echo. Returns nanoseconds, unsorted.
    fn measure(&mut self, echo: usize, samples: usize, gap: Duration) -> Result<Vec<u64>> {
        let id = self.sessions[echo].id;
        let keys: Vec<Utf8Bytes> = KEYS.iter().map(|&k| text_msg(&ClientMsg::Input { session_id: id, data: (k as char).to_string() })).collect();
        let esc = text_msg(&ClientMsg::Input { session_id: id, data: "\x1b".into() });
        let mut lat = Vec::with_capacity(samples);
        for i in 0..samples {
            let k = i % KEYS.len();
            if k == 0 {
                // Esc clears cmd's line; wait out its redraw so it cannot be mistaken for an echo.
                self.send(esc.clone())?;
                self.settle(echo, Duration::from_millis(100), Duration::from_secs(60))?;
            } else if !gap.is_zero() {
                self.pump(Instant::now() + gap, None)?;
            }
            let msg = keys[k].clone();
            let sent = Instant::now();
            self.send(msg)?;
            let Some(got) = self.pump(sent + Duration::from_secs(60), Some((id, KEYS[k])))? else {
                bail!("no echo of {:?} within 60 s (sample {i})", KEYS[k] as char);
            };
            lat.push((got - sent).as_nanos() as u64);
        }
        Ok(lat)
    }

    fn resyncs(&self) -> u32 {
        self.sessions.iter().map(|s| s.attached.saturating_sub(1)).sum()
    }

    /// Kills every session but the first `keep`, and waits for them to exit.
    fn kill_from(&mut self, keep: usize) -> Result<()> {
        for i in keep..self.sessions.len() {
            let id = self.sessions[i].id;
            self.send(text_msg(&ClientMsg::Kill { session_id: id }))?;
        }
        self.wait_for(Duration::from_secs(20), "killed sessions to exit", |b| b.sessions[keep..].iter().all(|s| s.exited))?;
        self.sessions.truncate(keep);
        Ok(())
    }
}

/// This process's CPU time (kernel + user).
fn process_cpu() -> Duration {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    // SAFETY: the pseudo-handle needs no closing; the out pointers are valid FILETIMEs.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut t[0], &mut t[1], &mut t[2], &mut t[3]) };
    if ok == 0 {
        return Duration::ZERO;
    }
    let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    Duration::from_nanos((ticks(t[2]) + ticks(t[3])) * 100)
}

fn ms(ns: u64) -> String {
    format!("{:.2} ms", ns as f64 / 1e6)
}

fn kib_s(bytes: u64, window: Duration) -> String {
    let rate = bytes as f64 / window.as_secs_f64();
    if rate >= 1024.0 * 1024.0 { format!("{:.2} MiB/s", rate / 1024.0 / 1024.0) } else { format!("{:.1} KiB/s", rate / 1024.0) }
}

fn verdict(ok: bool) -> &'static str {
    if ok { "PASS" } else { "FAIL" }
}

/// Measures the echo session with the current sessions attached.
fn run_measure(b: &mut Bench, a: &Args, name: &'static str, detail: String, gate: Gate) -> Result<Measured> {
    let before: Vec<(u64, u64, u32)> = b.sessions.iter().map(|s| (s.bytes, s.frames, s.attached)).collect();
    let peek_before: u64 = b.sessions.iter().filter(|s| s.peeked).map(|s| s.peek_frames).sum();
    let cpu = process_cpu();
    let start = Instant::now();
    let mut lat = b.measure(0, a.samples, a.gap)?;
    let window = start.elapsed();
    if let Some(t) = b.trace.as_mut().map(std::mem::take) {
        for (i, (frame, ns)) in t.iter().zip(&lat).enumerate() {
            println!("  trace {name} #{i}: {} {:?}", ms(*ns), String::from_utf8_lossy(frame));
        }
    }
    let client_cpu = (process_cpu() - cpu).as_secs_f64() / window.as_secs_f64() * 100.0;
    let mut roles: Vec<RoleStat> = Vec::new();
    for (s, (bytes, frames, attached)) in b.sessions.iter().zip(before) {
        let label = match s.role {
            Role::Load(m) => m,
            Role::Idle => "idle",
            Role::Echo => "visible",
        };
        let (bytes, frames, resyncs) = (s.bytes - bytes, s.frames - frames, s.attached - attached);
        match roles.iter_mut().find(|r| r.label == label) {
            Some(r) => {
                r.sessions += 1;
                r.bytes += bytes;
                r.frames += frames;
                r.resyncs += resyncs;
            }
            None => roles.push(RoleStat { label, sessions: 1, bytes, frames, resyncs }),
        }
    }
    let peeked = b.sessions.iter().filter(|s| s.peeked).count();
    let peeks = (peeked > 0).then(|| (peeked, b.sessions.iter().filter(|s| s.peeked).map(|s| s.peek_frames).sum::<u64>() - peek_before));
    if let Some(s) = b.sessions.iter().skip(1).find(|s| s.exited) {
        bail!("hidden session {} ({:?}) exited during the measurement", s.id, s.role);
    }
    Ok(Measured {
        name,
        detail,
        echo: Summary::of(&mut lat).expect("at least one sample"),
        window,
        roles,
        client_cpu,
        gate,
        peeks,
    })
}

fn report(m: &Measured) -> bool {
    let e = &m.echo;
    println!("[{}] {}", m.name, m.detail);
    println!("  echo     n={}  p50 {}  p95 {}  p99 {}  max {}", e.n, ms(e.p50), ms(e.p95), ms(e.p99), ms(e.max));
    let hidden = &m.roles[1..];
    if !hidden.is_empty() {
        let total: u64 = hidden.iter().map(|r| r.bytes).sum();
        let parts: Vec<String> = hidden
            .iter()
            .map(|r| {
                let per_s = r.frames as f64 / m.window.as_secs_f64();
                let avg = r.bytes.checked_div(r.frames).unwrap_or(0);
                format!("{} {} {} in {per_s:.0} frames/s of {avg} B", r.sessions, r.label, kib_s(r.bytes, m.window))
            })
            .collect();
        println!("  hidden   {} received ({})", kib_s(total, m.window), parts.join(", "));
    }
    let resyncs: Vec<String> = m.roles.iter().map(|r| format!("{} {}", r.label, r.resyncs)).collect();
    println!("  resyncs  {} during the window ({})", m.roles.iter().map(|r| r.resyncs).sum::<u32>(), resyncs.join(", "));
    println!("  client   {:.0}% of one core over {:.1} s", m.client_cpu, m.window.as_secs_f64());
    if let Some((n, frames)) = m.peeks {
        println!("  peek     {}", peek_line(n, frames, m.window));
    }
    let limits = m.gate.limits();
    let (p95, p99) = within_budget(e, limits);
    let kind = match m.gate {
        Gate::Shown => "budget (not a plan gate here)",
        Gate::Budget => "gate",
        Gate::Idle => "idle gate (no timer on quiet output)",
    };
    println!("  {kind}: echo p95 <= {} ms {} | echo p99 <= {} ms {}", limits.0.as_millis(), verdict(p95), limits.1.as_millis(), verdict(p99));
    m.gate == Gate::Shown || (p95 && p99)
}

/// Gate A8's counter as the bench reports it: `N peeks: F frames/s each (T frames in W s)`.
fn peek_line(peeks: usize, frames: u64, window: Duration) -> String {
    let each = frames as f64 / peeks.max(1) as f64 / window.as_secs_f64();
    format!("{peeks} peeks: {each:.2} frames/s each ({frames} frames in {:.1} s)", window.as_secs_f64())
}

fn loadgen_command(loadgen: &Path, mode: &str, seed: u64) -> String {
    format!("& {} {mode} --seed {seed}", ps_quote(&loadgen.to_string_lossy()))
}

/// The `switch` scenario (module docs). True if the shown tab was resynced exactly once and then
/// streamed.
fn run_switch(b: &mut Bench, a: &Args, loadgen: &Path) -> Result<bool> {
    let cmd = format!("{} --burst-kib {} --kibps {}", loadgen_command(loadgen, "flood", a.seed), a.switch_burst_kib, a.switch_kibps);
    let idx = b.spawn(Role::Load("busy"), Some(cmd), b"case")?;
    b.wait_ready()?;
    // The burst outruns a slow client: the hidden tab is overrun, and stays so while it is busy.
    b.pump(Instant::now() + a.settle + Duration::from_secs(a.switch_burst_kib.div_ceil(2048)), None)?;
    let id = b.sessions[idx].id;
    let before = b.sessions[idx].attached;
    b.send(text_msg(&ClientMsg::Focus { session_id: id }))?;
    let shown = Instant::now();
    b.pump(shown + a.switch_secs, None)?;
    let end = Instant::now();
    let s = &b.sessions[idx];
    if s.exited {
        bail!("the busy session {id} exited while it was watched");
    }
    let resyncs = s.attached - before;
    println!(
        "[switch] 1 visible + 1 busy hidden ({} KiB burst, then {} KiB/s); once it is overrun, it is shown and watched for {} s",
        a.switch_burst_kib,
        a.switch_kibps,
        a.switch_secs.as_secs()
    );
    println!("  resyncs  {resyncs} of the shown tab");
    let streams = match s.replay {
        Some((replay, at)) if resyncs > 0 => {
            let live = end.saturating_duration_since(at);
            println!(
                "  shown    last replay {:.2} MiB read {:.2} s after it was shown, then live {} for {:.1} s",
                replay as f64 / 1048576.0,
                at.saturating_duration_since(shown).as_secs_f64(),
                kib_s(s.after_replay, live),
                live.as_secs_f64()
            );
            // Live at no less than half the rate the program writes (the console adds escapes).
            s.after_replay as f64 >= live.as_secs_f64() * (a.switch_kibps * 512) as f64 && live >= a.switch_secs / 2
        }
        _ => {
            println!("  shown    no resync: it was not overrun while hidden (is the client slower than the burst?)");
            false
        }
    };
    let ok = resyncs == 1 && streams;
    println!("  gate: exactly one resync, then streaming {}", verdict(ok));
    Ok(ok)
}

fn run(a: &Args) -> Result<bool> {
    let state_dir = match &a.state_dir {
        Some(d) => d.clone(),
        None => kaava_ipc::paths::state_dir()?,
    };
    let ep = endpoint::read_live(&state_dir).ok_or_else(|| {
        anyhow!("no live supervisor for state dir {} (start one: set KAAVA_STATE_DIR and run `kaava-supervisor run`)", state_dir.display())
    })?;
    let loadgen = match &a.loadgen {
        Some(p) => p.clone(),
        None => std::env::current_exe()?.with_file_name("kaava-loadgen.exe"),
    };
    if a.scenario != Scenario::Idle && !loadgen.is_file() {
        bail!("load generator not found at {} (build it, or pass --loadgen)", loadgen.display());
    }
    let consumer = Consumer { bytes_per_sec: a.consume_mibps.map(|m| m * 1024.0 * 1024.0), per_frame: a.frame_cost };
    let mut b = Bench::connect(ep.port, &ep.token, consumer, a.trace)?;
    let consume = match (a.consume_mibps, a.frame_cost.is_zero()) {
        (None, true) => "unlimited".to_string(),
        (rate, _) => format!(
            "simulated: {} + {} µs per message",
            rate.map_or("no byte limit".to_string(), |x| format!("{x} MiB/s")),
            a.frame_cost.as_micros()
        ),
    };
    println!("kaava-echo-bench: supervisor pid {} on port {}, state dir {}", ep.pid, ep.port, state_dir.display());
    println!(
        "  visible session: cmd.exe line editor in PowerShell, 120x30; {} samples, {} ms between keys; client consume rate {consume}",
        a.samples,
        a.gap.as_millis()
    );
    println!("  clock: std::time::Instant (QueryPerformanceCounter); load seeds start at {}", a.seed);

    let echo_cmd = format!("cmd.exe /d /k {}", ps_quote("prompt $Q$G"));
    b.spawn(Role::Echo, Some(echo_cmd), ECHO_PROMPT)?;
    // As the UI does for the tab it shows.
    let focus = !a.no_focus && b.features.iter().any(|f| f == kaava_ipc::FEATURE_FOCUS);
    if focus {
        let id = b.sessions[0].id;
        b.send(text_msg(&ClientMsg::Focus { session_id: id }))?;
    }
    println!("  focus: {}", if focus { "sent for the visible session" } else { "not sent (--no-focus, or the supervisor predates it)" });
    b.wait_ready()?;
    b.settle(0, Duration::from_millis(300), Duration::from_secs(10))?;

    let mut ok = true;
    let mut results = vec![run_measure(&mut b, a, "idle", "1 session attached, nothing else running".into(), Gate::Idle)?];
    ok &= report(&results[0]);

    let mut seed = a.seed;
    // `--fill-lines`: each hidden session's history is filled first.
    let fill = |seed: u64| if a.fill_lines > 0 { format!("{} --frames {}; ", loadgen_command(&loadgen, "flood", seed + 1000), a.fill_lines) } else { String::new() };
    let mut load = |b: &mut Bench, mode: &'static str, n: usize| -> Result<()> {
        for _ in 0..n {
            let watch: &'static [u8] = if mode == "flood" { b"case" } else { b"Working" };
            b.spawn(Role::Load(mode), Some(format!("{}{}", fill(seed), loadgen_command(&loadgen, mode, seed))), watch)?;
            seed += 1;
        }
        Ok(())
    };
    let scenarios: &[Scenario] = match a.scenario {
        Scenario::Idle => &[],
        Scenario::Flood => &[Scenario::Flood],
        Scenario::Agents => &[Scenario::Agents],
        Scenario::All => &[Scenario::Flood, Scenario::Agents],
        Scenario::Switch => {
            ok &= run_switch(&mut b, a, &loadgen)?;
            &[]
        }
    };
    for (n, sc) in scenarios.iter().enumerate() {
        if n > 0 {
            b.kill_from(1)?;
        }
        let (name, detail, gate) = match sc {
            Scenario::Flood => {
                load(&mut b, a.claude_mode, a.claude_like)?;
                load(&mut b, "flood", a.floods)?;
                // Gate A9: a Peek open on each flood tab (the last ones spawned), at its most.
                if a.peek {
                    let floods: Vec<SessionId> = b.sessions.iter().rev().take(a.floods).map(|s| s.id).collect();
                    for id in floods {
                        b.send(text_msg(&ClientMsg::PeekStart { session_id: id, fps: kaava_ipc::MAX_PEEK_FPS }))?;
                        if let Some(s) = b.sessions.iter_mut().find(|s| s.id == id) {
                            s.peeked = true;
                        }
                    }
                }
                let peeked = if a.peek { ", each flood peeked at 4 fps" } else { "" };
                ("flood", format!("1 visible + {} claude-like + {} flood hidden{peeked}, all on this connection", a.claude_like, a.floods), Gate::Budget)
            }
            Scenario::Agents => {
                let idle = a.agents - 1 - a.agents_claude_like - a.agents_light;
                load(&mut b, a.claude_mode, a.agents_claude_like)?;
                load(&mut b, "light", a.agents_light)?;
                for i in 0..idle {
                    if a.fill_lines > 0 {
                        b.spawn(Role::Idle, Some(format!("{}'kaava-' + 'filled'", fill(2000 + i as u64))), b"kaava-filled")?;
                    } else {
                        b.spawn(Role::Idle, None, b"PS ")?;
                    }
                }
                (
                    "agents",
                    format!(
                        "{} sessions, 1 visible + {} claude-like + {} light + {idle} idle shells hidden",
                        a.agents, a.agents_claude_like, a.agents_light
                    ),
                    Gate::Shown,
                )
            }
            Scenario::Idle | Scenario::All | Scenario::Switch => unreachable!(),
        };
        b.wait_ready()?;
        b.pump(Instant::now() + a.settle, None)?;
        let m = run_measure(&mut b, a, name, detail, gate)?;
        ok &= report(&m);
        results.push(m);
        if !a.hold.is_zero() {
            println!("  holding this load for {} s (run scripts\\perf-sample.ps1 now)", a.hold.as_secs());
            let before = b.resyncs();
            b.pump(Instant::now() + a.hold, None)?;
            println!("  resyncs while holding: {}", b.resyncs() - before);
        }
    }
    println!("total resyncs this run: {}", b.resyncs());
    if !b.errors.is_empty() {
        println!("supervisor errors: {:?}", b.errors);
    }
    if !a.keep {
        b.kill_from(0)?;
    }
    let _ = b.ws.close(None);
    Ok(ok)
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("kaava-echo-bench: {e:#}\n{USAGE}");
            std::process::exit(2);
        }
    };
    match run(&args) {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(e) => {
            eprintln!("kaava-echo-bench: {e:#}");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(chunks: &[&[u8]]) -> String {
        let mut s = Scan::default();
        let mut out = Vec::new();
        for c in chunks {
            s.feed(c, |b| out.push(b));
        }
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn nearest_rank_percentiles() {
        let hundred: Vec<u64> = (1..=100).collect();
        assert_eq!([50, 95, 99, 100].map(|p| percentile(&hundred, p)), [50, 95, 99, 100]);
        let three_hundred: Vec<u64> = (1..=300).collect();
        assert_eq!([50, 95, 99, 100].map(|p| percentile(&three_hundred, p)), [150, 285, 297, 300]);
        assert_eq!([0, 50, 95, 100].map(|p| percentile(&[10, 20, 30], p)), [10, 20, 30, 30]);
        assert_eq!([50, 99].map(|p| percentile(&[7], p)), [7, 7]);
    }

    #[test]
    fn summary_sorts_and_reports_max() {
        let mut v = vec![9_000, 1_000, 5_000, 3_000, 7_000];
        assert_eq!(Summary::of(&mut v), Some(Summary { n: 5, p50: 5_000, p95: 9_000, p99: 9_000, max: 9_000 }));
        assert_eq!(Summary::of(&mut []), None);
    }

    /// Gate A8's line, as the perf harness reads it (ui-perf-lib parsePeek's fixture is this line).
    #[test]
    fn the_peek_line_is_frames_a_second_per_peek() {
        assert_eq!(peek_line(1, 120, Duration::from_millis(30_200)), "1 peeks: 3.97 frames/s each (120 frames in 30.2 s)");
        assert_eq!(peek_line(2, 240, Duration::from_secs(30)), "2 peeks: 4.00 frames/s each (240 frames in 30.0 s)");
    }

    #[test]
    fn budget_is_inclusive_at_the_limit() {
        let s = |p95: u64, p99: u64| Summary { n: 1, p50: 0, p95, p99, max: p99 };
        let plan = Gate::Budget.limits();
        assert_eq!(within_budget(&s(15_000_000, 50_000_000), plan), (true, true));
        assert_eq!(within_budget(&s(15_000_001, 50_000_001), plan), (false, false));
        assert_eq!(within_budget(&s(1_000_000, 50_000_001), plan), (true, false));
        assert_eq!(Gate::Shown.limits(), plan);
        let idle = Gate::Idle.limits();
        assert_eq!(within_budget(&s(1_000_000, 5_000_000), idle), (true, true));
        assert_eq!(within_budget(&s(1_000_001, 5_000_001), idle), (false, false));
    }

    #[test]
    fn scanner_skips_escape_sequences() {
        assert_eq!(text(&[b"\x1b[?25l=>\x1b[?25h"]), "=>");
        assert_eq!(text(&[b"\x1b[38;2;214;178;94mab\x1b[0m"]), "ab");
        assert_eq!(text(&[b"\x1b]0;title here\x07x\x1b]8;;uri\x1b\\y"]), "xy");
        assert_eq!(text(&[b"\x1bc\x1b7\x1b(Bz\r\n\x08\x7f"]), "z");
        assert_eq!(text(&[b"\x1bP1$rq\x1b\\k"]), "k");
    }

    #[test]
    fn scanner_state_carries_across_frames() {
        assert_eq!(text(&[b"\x1b[?2", b"5h", b"a"]), "a");
        assert_eq!(text(&[b"\x1b", b"[0m", b"b"]), "b");
        assert_eq!(text(&[b"\x1b]0;ti", b"tle\x1b", b"\\c"]), "c");
    }

    #[test]
    fn watch_finds_a_needle_across_pushes() {
        let mut w = Watch::new(b"=>");
        for &b in b"PS C:\\> cmd =$G" {
            w.push(b);
        }
        assert!(!w.found);
        for &b in b"=>" {
            w.push(b);
        }
        assert!(w.found);
    }

    #[test]
    fn keys_on_a_line_are_distinct_and_never_in_the_prompt() {
        let mut k = KEYS.to_vec();
        k.sort_unstable();
        k.dedup();
        assert_eq!(k.len(), KEYS.len());
        assert!(KEYS.iter().all(|c| !ECHO_PROMPT.contains(c)));
    }

    #[test]
    fn consumer_cost_is_per_message_plus_per_byte() {
        let mib = 1024.0 * 1024.0;
        assert_eq!(Consumer { bytes_per_sec: None, per_frame: Duration::ZERO }.cost(1 << 20), Duration::ZERO);
        assert_eq!(Consumer { bytes_per_sec: Some(2.0 * mib), per_frame: Duration::ZERO }.cost(1 << 20), Duration::from_millis(500));
        assert_eq!(Consumer { bytes_per_sec: Some(mib), per_frame: Duration::from_micros(30) }.cost(2048), Duration::from_nanos(30_000 + 1_953_125));
        assert_eq!(Consumer { bytes_per_sec: None, per_frame: Duration::from_micros(30) }.cost(77), Duration::from_micros(30));
    }

    #[test]
    fn powershell_quoting() {
        assert_eq!(ps_quote(r"C:\a b\x.exe"), r"'C:\a b\x.exe'");
        assert_eq!(ps_quote("it's"), "'it''s'");
        assert_eq!(loadgen_command(Path::new(r"C:\t\kaava-loadgen.exe"), "flood", 3), r"& 'C:\t\kaava-loadgen.exe' flood --seed 3");
    }

    #[test]
    fn args() {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_args(&s(&["--scenario", "agents", "--samples", "50", "--consume-mibps", "2.5", "--hold-secs", "30", "--frame-cost-us", "20"])).unwrap();
        assert_eq!(
            (a.scenario, a.samples, a.consume_mibps, a.hold, a.frame_cost),
            (Scenario::Agents, 50, Some(2.5), Duration::from_secs(30), Duration::from_micros(20))
        );
        assert_eq!(parse_args(&[]).unwrap(), Args::default());
        assert!(parse_args(&s(&["--scenario", "fast"])).is_err());
        assert!(parse_args(&s(&["--samples", "0"])).is_err());
        assert!(parse_args(&s(&["--consume-mibps", "0"])).is_err());
        assert!(parse_args(&s(&["--agents", "5", "--agents-claude-like", "2", "--agents-light", "3"])).is_err());
        assert!(parse_args(&s(&["--agents", "6", "--agents-claude-like", "2", "--agents-light", "3"])).is_ok());
        assert!(parse_args(&s(&["--bogus"])).is_err());
        assert!(parse_args(&s(&["--no-focus"])).unwrap().no_focus);
        // Gate A9's peek client: off unless asked for.
        assert!(parse_args(&s(&["--peek"])).unwrap().peek);
        assert!(!Args::default().peek);
        assert_eq!(parse_args(&s(&["--scenario", "agents", "--fill-lines", "10000"])).unwrap().fill_lines, 10_000);
        let a = parse_args(&s(&["--scenario", "switch", "--switch-kibps", "200", "--switch-burst-kib", "4096", "--switch-secs", "5"])).unwrap();
        assert_eq!((a.scenario, a.switch_kibps, a.switch_burst_kib, a.switch_secs), (Scenario::Switch, 200, 4096, Duration::from_secs(5)));
    }
}
