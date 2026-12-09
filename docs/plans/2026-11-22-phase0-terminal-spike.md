# Phase 0 · Experiment 1 — Terminal Spike Implementation Plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task.

**Goal:** Run interactive Claude Code inside a Kaava (Tauri) window on Windows with full terminal parity, with sessions living in a separate supervisor process so they survive the UI being killed and reattach with history.

**Architecture:** Two processes. `kaava-supervisor` is a long-lived, headless Rust process that owns ConPTY sessions (via `portable-pty`), keeps a per-session scrollback ring buffer, and serves a token-authenticated WebSocket on `127.0.0.1`. The Tauri app (`kaava-desktop`) only locates or launches the supervisor and hands its endpoint to the webview; the webview (xterm.js) talks to the supervisor directly over WebSocket: JSON text frames for control, binary frames (4-byte LE session id + raw bytes) for PTY output. A shared crate `kaava-ipc` holds the wire types, frame codec, endpoint file and launcher so both sides agree by construction.

**Tech Stack:** Rust 1.100 (edition 2024), Tauri 2.12, portable-pty 0.9 (ConPTY), tokio + tokio-tungstenite 0.30, TypeScript + Vite 8 + Vitest 5, xterm.js 6 (fit, webgl, unicode11 addons), pnpm.

**Scope (decided 2026-11-22):** Windows only. Claude Code + PowerShell only. No multi-provider anything. No SQLite yet (scrollback is in-memory in the supervisor; persistence across *supervisor* restarts is Phase 1). No binder rail, no agent rail.

**Pass / fail for this experiment** (recorded in `docs/spikes/2026-11-22-terminal-spike-results.md`, Task 13):
truecolor + box drawing correct · smooth streaming and typing · resize reflows · Ctrl+C interrupts when nothing is selected · permission prompts are navigable · copy/paste work · **kill the UI process → relaunch → tab reappears with history and Claude is still alive** · **speed budgets met under 9 busy sessions, with lower overhead than VS Code** · **Claude behaves identically to Windows Terminal (MCP, plugins, desktop access, fresh environment)**.

**Known spike limitations (accepted, revisit in Phase 1):**
- Reattach replays raw bytes from a 4 MiB ring buffer; if the buffer wrapped mid-escape-sequence the first screen may glitch until the app redraws, and modes an app set once at startup (bracketed paste `?2004h`, a hidden cursor `?25l`, focus reports `?1004h`) are lost once the ring has wrapped past them. Hidden tabs keep their terminal (Task 8, "hidden tabs are paused" and "hidden tabs stream while light"): a light hidden tab streams on, a heavy one is caught up, so the modes are kept; a full replay, and with it the limitation, happens on a reattach (UI restart, reconnect), a resync, the first output (or show) of a tab restored hidden, and a tab held until the ring wrapped past where it left off (a flooding tab). Next task: a headless VT in the supervisor (`alacritty_terminal`) keeps each session's screen and modes, and full replays become screen snapshots, with no protocol change (the client applies whatever `attached` and the frame after it hold).
- Single-instance check has a startup race if two launchers start the supervisor at the same instant.
- Output queued toward a stalled client is bounded (8 MiB and 500 ms per connection, Task 8); the session responsible is overrun and later resynced with a fresh replay, so a client that falls that far behind sees a jump to the current scrollback rather than every byte. Hidden tabs stream only while light (Task 8, "hidden tabs stream while light"), and a hidden lane overrun is held, not resynced, so this concerns the tab shown and older clients.

## Performance principles (added 2026-11-22 — speed is a top requirement)

Many-session slowdowns in VS Code come from work happening in the UI/extension-host processes: every terminal rendering, file watchers, language servers, and output being shuttled through several process hops. Kaava's rules:

1. **The UI process only renders what's visible.** PTY I/O, buffering and session state live in the Rust supervisor (no GC, no UI thread). Hidden tabs cost the UI almost nothing: a hidden tab gets its output only while it is light (under 128 KiB/s, merged into a few messages a second) so that its terminal answers the app's queries, and a heavy one gets none and is caught up later (`pause`, Task 8); a hidden terminal parses but never renders (xterm.js patched so that it really does not, Task 8). (Before that, xterm.js parsed every hidden tab's output: a hidden 3.7 MiB/s flood cost the WebView2 renderer a third of a core.)
2. **One WebGL context, on the visible terminal.** Browsers cap WebGL contexts (~16 per page); hidden tabs dispose theirs and fall back to nothing until shown (Task 11).
3. **One hop, binary frames.** PTY bytes go supervisor → webview directly over a local WebSocket as raw binary — no JSON/base64, no Tauri IPC in the hot path.
4. **Coalesce under load, never delay when idle.** Each session merges output that arrives back to back (≤ 1 ms or 64 KiB) before it is broadcast, and the writer merges what queued up behind a slow socket; the first output after a quiet period, such as a keystroke echo, is sent immediately, with no timer (Task 8).
5. **Nothing runs that you didn't open.** No file watching, indexing, or background services in Phase 0.
6. **Measured, not assumed.** Task 12 adds a load generator, an echo-latency benchmark, and a CPU/memory sampler that separates *Kaava overhead* from *workload* (Claude, shells), and runs the same sampler against VS Code.

Kaava cannot make Claude Code itself lighter — each Claude session is its own process with its own memory, wherever it runs. The goal is that Kaava's own overhead is small and does not grow meaningfully as sessions are added.

**Proposed budgets (validate in Task 12, adjust with evidence):** with 8 Claude-like sessions + 1 output flood running and one visible tab —
- keystroke echo through the supervisor: p95 ≤ 15 ms, p99 ≤ 50 ms;
- Kaava overhead (UI + WebView2 + supervisor): ≤ 10 % of one core with a Claude-like tab visible;
- going from 1 to 8 hidden busy sessions adds ≤ 3 percentage points of UI CPU;
- supervisor memory ≤ 50 MB + scrollback (≤ 4 MiB per session).

## Native process parity (added 2026-11-22)

Sessions must behave exactly as if started from Windows Terminal, so everything Claude Code can do there — MCP servers, plugins, hooks, skills, Claude in Chrome, computer use, git credentials, ssh-agent, launching GUI apps — works in Kaava.

1. **Ordinary processes in your desktop session.** Sessions run as you, at your normal integrity level, on your interactive desktop (the supervisor is detached from any console but not from your desktop). Screen capture and input automation behave as in any terminal. Like any non-elevated terminal, they cannot drive elevated (admin) windows — that is Windows' UIPI rule, not a Kaava limit.
2. **Fresh environment per session.** Each new session gets its environment built from your current Windows profile (`CreateEnvironmentBlock`, as Windows Terminal does), not copied from the supervisor. A PATH change (e.g. installing a tool) shows up in the next new tab without restarting anything, and build-tool variables (`CARGO_*`, `TAURI_*`) never leak into your sessions (Task 5b).
3. **Your Claude config, untouched.** Kaava passes no flags and writes no config; Claude reads `~/.claude` exactly as it does in Windows Terminal. Kaava adds only `COLORTERM=truecolor` and `TERM_PROGRAM=kaava` (so tools can detect Kaava later). It does not set `TERM` (Windows Terminal doesn't either) and does not fake `WT_SESSION`; any tool feature gated on `WT_SESSION` is noted in Task 13 row ★14.
4. **Verified by hand** in Task 13: `/mcp` and `/doctor` match Windows Terminal; `start notepad` opens a window; a user env var set after Kaava started is visible in a new tab.
5. **The same console host as Windows Terminal** (added 2026-11-23). Every session runs under the OpenConsole that Windows Terminal 1.25 ships, not System32's inbox `conhost.exe`: Microsoft's `Microsoft.Windows.Console.ConPTY` 1.25.261109001 (`conpty.dll` + `OpenConsole.exe`, vendored in `vendor/conpty/`, see "Third-party binaries" below), put next to `kaava-supervisor.exe` and loaded from there by full path (`dll_search::load_conpty`). A missing bundle falls back to the inbox conhost, never to anything on PATH; `supervisor.log` says which host the sessions get.
6. **Keys as in Windows Terminal, kitty keyboard protocol included** (added 2026-11-23). In ConPTY mode OpenConsole leaves the kitty keyboard protocol to the terminal (it passes `CSI = f;m u`, `CSI > f u`, `CSI < n u` and `CSI ? u` through and does nothing with them), as Windows Terminal's own `Terminal` does. Kaava does what WT's terminal does: the supervisor keeps each session's kitty flags (main/alternate screen stacks), the client answers `CSI ? u`, and while an app has flags set every key is encoded as WT encodes it (`kitty.ts`, a port of `terminalInput.cpp`), ahead of win32-input-mode. So Claude Code turns kitty on (`CSI > 5 u`) in Kaava as in WT, and Shift+Enter reaches it as `CSI 13;2u`: a newline, not a submit. Kaava keeps `TERM_PROGRAM=kaava` (no WT impersonation); Claude Code enables kitty only after its `CSI ? u` probe is answered before its DA1 probe, which Kaava guarantees.

## Third-party binaries (added 2026-11-23)

`vendor/conpty/1.25.261109001/x64/` holds `conpty.dll` and `OpenConsole.exe` from Microsoft's NuGet package **Microsoft.Windows.Console.ConPTY 1.25.261109001** (publisher Microsoft, licence **MIT**, project <https://github.com/microsoft/terminal>), with the package's nuspec and the MIT licence text (`LICENSE`, `Copyright (c) Microsoft Corporation`; the package itself ships no licence file, its nuspec declares `MIT`). Downloaded from nuget.org on 2026-11-23 with the user's approval; the nupkg's sha512 matched nuget.org's, and both files carry valid Microsoft Authenticode signatures (signer `CN=Microsoft Corporation`, issuer `Microsoft Code Signing PCA 2024`). `vendor/conpty/1.25.261109001/README.md` records the source URL, hashes, signer and how to update. `crates/kaava-supervisor/build.rs` fails the build if either file's SHA-256 differs from the recorded one, and `.gitattributes` keeps them byte for byte (`binary`). Redistribution needs only the MIT notice shipped alongside (the `LICENSE` file).

`apps/desktop/patches/@xterm__xterm@6.0.0.patch` (added 2026-11-23) patches xterm.js 6.0.0 (MIT) through pnpm's `patchedDependencies`. A hidden terminal no longer renders every row when its output scrolls (Task 8, "hidden tabs stream while light"). pnpm fails the install if the patch no longer applies, so a new xterm.js version cannot drop it silently.

---

## Conventions for every task

- All paths are relative to the repo root `C:\Users\<user>\Documents\Coding Projects\kaava-IDE`.
- Shell is PowerShell. If `cargo` is not found in a fresh tool shell, prefix with `$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path";`.
- Tests must earn their pass: assert on real output of the unit for inputs that matter, include a boundary and a failing case. Never assert on a value you constructed yourself.
- PTY tests are Windows-only by nature (they launch `cmd.exe` / `powershell.exe`); that is fine — Windows is the only target.

---

### Task 0: Repository skeleton

**Files:**
- Create: `.gitignore`
- Create: `Cargo.toml` (workspace)
- Create: `README.md`

**Step 1: Write the files**

`.gitignore`
```gitignore
/target/
node_modules/
/apps/desktop/dist/
/apps/desktop/src-tauri/gen/
*.log
```

`Cargo.toml`
```toml
[workspace]
resolver = "3"
members = ["crates/kaava-ipc", "crates/kaava-supervisor", "apps/desktop/src-tauri"]

[workspace.package]
version = "0.0.1"
edition = "2024"

[workspace.dependencies]
anyhow = "1"
futures-util = { version = "0.3", default-features = false, features = ["sink", "std"] }
portable-pty = "0.9"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tempfile = "3"
tokio = { version = "1", features = ["rt-multi-thread", "macros", "net", "sync", "time"] }
tokio-tungstenite = "0.30"
uuid = { version = "1", features = ["v4"] }
```

`README.md`
```markdown
# Kaava

Terminal-first AI development command center. Canonical product spec: `planning docs/Kaava_Master_Product_Blueprint.docx`.

## Layout
- `crates/kaava-ipc` — wire protocol, output frame codec, endpoint file, supervisor launcher
- `crates/kaava-supervisor` — headless process that owns PTY sessions
- `apps/desktop` — Tauri 2 shell + xterm.js frontend

## Dev
    cargo test --workspace
    cd apps/desktop; pnpm install; pnpm test; pnpm tauri dev
```

**Step 2: Commit** (workspace members don't exist yet; that's fine until Task 1 — do not run cargo yet)

```powershell
git add .gitignore Cargo.toml README.md "planning docs" docs
git commit -m "chore: repo skeleton, planning docs, phase 0 plan"
```

---

### Task 1: `kaava-ipc` wire messages + shared contract fixture

The TypeScript frontend and the Rust supervisor must agree on JSON shapes. One fixture file is asserted by **both** test suites.

**Files:**
- Create: `crates/kaava-ipc/Cargo.toml`
- Create: `crates/kaava-ipc/src/lib.rs`
- Create: `crates/kaava-ipc/src/messages.rs`
- Create: `crates/kaava-ipc/fixtures/client_msgs.json`
- Test: `crates/kaava-ipc/tests/contract.rs`

Temporarily drop `crates/kaava-supervisor` and `apps/desktop/src-tauri` from the workspace `members` until their tasks (re-add each when created), or cargo refuses to run.

**Step 1: Write the fixture and the failing test**

`crates/kaava-ipc/fixtures/client_msgs.json`
```json
[
  { "name": "hello",        "json": { "type": "hello", "token": "t0k" } },
  { "name": "spawn",        "json": { "type": "spawn", "program": "claude", "cwd": "C:\\work", "cols": 120, "rows": 40 } },
  { "name": "spawn_no_cwd", "json": { "type": "spawn", "program": "shell", "cwd": null, "cols": 80, "rows": 24 } },
  { "name": "list",         "json": { "type": "list" } },
  { "name": "attach",       "json": { "type": "attach", "session_id": 3 } },
  { "name": "detach",       "json": { "type": "detach", "session_id": 3 } },
  { "name": "input",        "json": { "type": "input", "session_id": 3, "data": "\u0003" } },
  { "name": "resize",       "json": { "type": "resize", "session_id": 3, "cols": 100, "rows": 30 } },
  { "name": "kill",         "json": { "type": "kill", "session_id": 3 } },
  { "name": "shutdown",     "json": { "type": "shutdown" } }
]
```

`crates/kaava-ipc/tests/contract.rs`
```rust
use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionInfo};
use serde_json::{Value, json};

fn fixture() -> Vec<(String, Value)> {
    let raw: Value = serde_json::from_str(include_str!("../fixtures/client_msgs.json")).unwrap();
    raw.as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap().to_string(), e["json"].clone()))
        .collect()
}

fn expected(name: &str) -> ClientMsg {
    match name {
        "hello" => ClientMsg::Hello { token: "t0k".into() },
        "spawn" => ClientMsg::Spawn { program: Program::Claude, cwd: Some("C:\\work".into()), cols: 120, rows: 40 },
        "spawn_no_cwd" => ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 80, rows: 24 },
        "list" => ClientMsg::List,
        "attach" => ClientMsg::Attach { session_id: 3 },
        "detach" => ClientMsg::Detach { session_id: 3 },
        "input" => ClientMsg::Input { session_id: 3, data: "\u{3}".into() },
        "resize" => ClientMsg::Resize { session_id: 3, cols: 100, rows: 30 },
        "kill" => ClientMsg::Kill { session_id: 3 },
        "shutdown" => ClientMsg::Shutdown,
        other => panic!("fixture entry {other:?} has no expected value"),
    }
}

#[test]
fn client_messages_match_shared_fixture_in_both_directions() {
    let fx = fixture();
    assert_eq!(fx.len(), 10, "every ClientMsg variant needs a fixture entry");
    for (name, json) in fx {
        let want = expected(&name);
        let parsed: ClientMsg =
            serde_json::from_value(json.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(parsed, want, "{name}: deserialize");
        assert_eq!(serde_json::to_value(&want).unwrap(), json, "{name}: serialize");
    }
}

#[test]
fn unknown_message_type_is_rejected() {
    assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"format_disk"}"#).is_err());
}

#[test]
fn spawn_with_wrong_field_type_is_rejected() {
    let bad = r#"{"type":"spawn","program":"claude","cwd":null,"cols":-1,"rows":24}"#;
    assert!(serde_json::from_str::<ClientMsg>(bad).is_err());
}

#[test]
fn server_messages_have_the_shape_the_frontend_switches_on() {
    let info = SessionInfo {
        session_id: 2,
        title: "S02 · Shell".into(),
        program: Program::Shell,
        alive: false,
        exit_code: Some(7),
    };
    assert_eq!(
        serde_json::to_value(ServerMsg::Spawned { session: info }).unwrap(),
        json!({"type":"spawned","session":{"session_id":2,"title":"S02 · Shell","program":"shell","alive":false,"exit_code":7}})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Exited { session_id: 3, exit_code: None }).unwrap(),
        json!({"type":"exited","session_id":3,"exit_code":null})
    );
    assert_eq!(
        serde_json::to_value(ServerMsg::Error { message: "x".into() }).unwrap(),
        json!({"type":"error","message":"x"})
    );
}
```

`crates/kaava-ipc/Cargo.toml`
```toml
[package]
name = "kaava-ipc"
version.workspace = true
edition.workspace = true

[dependencies]
serde.workspace = true
serde_json.workspace = true

[dev-dependencies]
tempfile.workspace = true
```

`crates/kaava-ipc/src/lib.rs` (empty modules for now)
```rust
//! Everything a client needs to reach the Kaava supervisor: wire messages, the
//! output frame codec, the endpoint file, and the supervisor launcher.
pub mod messages;

pub use messages::{ClientMsg, Program, ServerMsg, SessionId, SessionInfo};
```
and an empty `crates/kaava-ipc/src/messages.rs`.

**Step 2: Run test to verify it fails**

Run: `cargo test -p kaava-ipc --test contract`
Expected: FAIL to compile — `ClientMsg`, `Program`, … not found.

**Step 3: Implement `messages.rs`**

```rust
use serde::{Deserialize, Serialize};

pub type SessionId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Program {
    Claude,
    Shell,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: SessionId,
    pub title: String,
    pub program: Program,
    pub alive: bool,
    pub exit_code: Option<u32>,
}

/// Client → supervisor, sent as WebSocket text frames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello { token: String },
    Spawn { program: Program, cwd: Option<String>, cols: u16, rows: u16 },
    List,
    Attach { session_id: SessionId },
    Detach { session_id: SessionId },
    Input { session_id: SessionId, data: String },
    Resize { session_id: SessionId, cols: u16, rows: u16 },
    /// Kills a live session; removes an already-exited session from the list.
    Kill { session_id: SessionId },
    Shutdown,
}

/// Supervisor → client text frames. PTY output travels as binary frames (see `frame`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    Welcome { supervisor_version: String },
    Spawned { session: SessionInfo },
    Sessions { sessions: Vec<SessionInfo> },
    Attached { session: SessionInfo },
    Exited { session_id: SessionId, exit_code: Option<u32> },
    Error { message: String },
}
```

**Step 4: Run tests — expect PASS (4 tests).** `cargo test -p kaava-ipc --test contract`

**Step 5: Commit** `git add crates/kaava-ipc Cargo.toml; git commit -m "feat(ipc): wire messages with shared contract fixture"`

---

### Task 2: Output frame codec

**Files:**
- Create: `crates/kaava-ipc/src/frame.rs` (tests inline)
- Modify: `crates/kaava-ipc/src/lib.rs` — add `pub mod frame; pub use frame::{decode_output, encode_output};`

**Step 1: Write failing tests** (bottom of `frame.rs`, with stub fns that `todo!()`)

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_id_is_little_endian_and_payload_follows() {
        let frame = encode_output(0x0102_0304, b"hi");
        assert_eq!(frame, vec![4, 3, 2, 1, b'h', b'i']);
        assert_eq!(decode_output(&frame), Some((0x0102_0304, &b"hi"[..])));
    }

    #[test]
    fn header_only_frame_is_empty_output() {
        assert_eq!(decode_output(&[7, 0, 0, 0]), Some((7, &[][..])));
    }

    #[test]
    fn frame_shorter_than_header_is_rejected() {
        assert_eq!(decode_output(&[1, 0, 0]), None);
        assert_eq!(decode_output(&[]), None);
    }
}
```

**Step 2:** `cargo test -p kaava-ipc frame` → FAIL (`todo!` panics).

**Step 3: Implement**

```rust
//! PTY output frames: `[session_id: u32 LE][raw bytes…]`, sent as WebSocket binary messages.
use crate::SessionId;

pub fn encode_output(session_id: SessionId, data: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(4 + data.len());
    frame.extend_from_slice(&session_id.to_le_bytes());
    frame.extend_from_slice(data);
    frame
}

pub fn decode_output(frame: &[u8]) -> Option<(SessionId, &[u8])> {
    let header: [u8; 4] = frame.get(..4)?.try_into().ok()?;
    Some((SessionId::from_le_bytes(header), &frame[4..]))
}
```

**Step 4:** PASS. **Step 5:** commit `feat(ipc): output frame codec`.

---

### Task 3: State dir + endpoint file

The supervisor writes `{port, token, pid, started}` to `%LOCALAPPDATA%\Kaava\supervisor.json` (override: `KAAVA_STATE_DIR`). "Live" means the file parses, **and** process `pid` is running with creation time `started`, **and** the port accepts a TCP connection.

**As built (review fixes, 2026-11-22).** The code below is the original sketch; `endpoint.rs` as built differs, and Tasks 4, 9 and 11 rely on it:
- **Contract.** `{ "port": u16, "token": string, "pid": u32, "started": u64 }`. `started` is the supervisor process's creation time (`GetProcessTimes`, FILETIME: 100 ns ticks since 1601 UTC). A pid alone can be reused by an unrelated process after the supervisor dies; pid + creation time cannot. A file without `started` (the first format) does not parse, so it reads as not live and is replaced. `endpoint::process_started(pid) -> Option<u64>` gives the value (`None` once the process has exited); `endpoint::port_accepts(port)` is the port half of the check.
- `read_live` = parses ∧ `process_started(pid) == Some(started)` ∧ `port_accepts(port)`.
- The file is written atomically (temp + rename) and created with a protected DACL granting the current user only (it holds the token).
- `Endpoint`'s `Debug` prints `token: "<redacted>"` (endpoints end up in logs and error messages).
- Lifecycle: the supervisor writes it once it listens, rewrites it if it goes missing or is replaced while it runs (Task 9), and removes it as its last step on a graceful shutdown. Clients never write or delete it.

**Files:**
- Create: `crates/kaava-ipc/src/paths.rs`
- Create: `crates/kaava-ipc/src/endpoint.rs` (tests inline)
- Modify: `crates/kaava-ipc/src/lib.rs` — `pub mod paths; pub mod endpoint; pub use endpoint::Endpoint;`

**Step 1: Failing tests** (in `endpoint.rs`)

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn ep(port: u16, pid: u32) -> Endpoint {
        Endpoint { port, token: "tok".into(), pid }
    }

    #[test]
    fn write_then_read_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &ep(4242, 9)).unwrap();
        assert_eq!(read(dir.path()), Some(ep(4242, 9)));
    }

    #[test]
    fn missing_or_garbage_file_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
        std::fs::write(endpoint_path(dir.path()), b"not json").unwrap();
        assert_eq!(read(dir.path()), None);
    }

    #[test]
    fn read_live_requires_a_listening_port() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        write(dir.path(), &ep(port, 1)).unwrap();
        assert_eq!(read_live(dir.path()), Some(ep(port, 1)));
        drop(listener);
        assert_eq!(read_live(dir.path()), None, "stale endpoint must not count as live");
    }

    #[test]
    fn remove_if_owned_only_removes_for_matching_pid() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &ep(1, 100)).unwrap();
        remove_if_owned(dir.path(), 101);
        assert!(endpoint_path(dir.path()).exists(), "another pid's file must survive");
        remove_if_owned(dir.path(), 100);
        assert!(!endpoint_path(dir.path()).exists());
    }
}
```

**Step 2:** run `cargo test -p kaava-ipc endpoint` → FAIL (compile).

**Step 3: Implement**

`paths.rs`
```rust
use std::{io, path::PathBuf};

/// Where the supervisor keeps its endpoint file and log. `KAAVA_STATE_DIR` overrides (tests use it).
pub fn state_dir() -> io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("KAAVA_STATE_DIR") {
        return Ok(PathBuf::from(dir));
    }
    std::env::var_os("LOCALAPPDATA")
        .map(|d| PathBuf::from(d).join("Kaava"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is not set"))
}
```

`endpoint.rs`
```rust
use std::{
    fs, io,
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

pub fn endpoint_path(state_dir: &Path) -> PathBuf {
    state_dir.join("supervisor.json")
}

pub fn read(state_dir: &Path) -> Option<Endpoint> {
    let bytes = fs::read(endpoint_path(state_dir)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The endpoint, but only if something is actually accepting connections on its port.
pub fn read_live(state_dir: &Path) -> Option<Endpoint> {
    let ep = read(state_dir)?;
    let addr = SocketAddr::from(([127, 0, 0, 1], ep.port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).ok()?;
    Some(ep)
}

/// Atomic write (temp file + rename) so readers never see a half-written file.
pub fn write(state_dir: &Path, ep: &Endpoint) -> io::Result<()> {
    fs::create_dir_all(state_dir)?;
    let path = endpoint_path(state_dir);
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(ep)?)?;
    fs::rename(tmp, path)
}

pub fn remove_if_owned(state_dir: &Path, pid: u32) {
    if read(state_dir).is_some_and(|ep| ep.pid == pid) {
        let _ = fs::remove_file(endpoint_path(state_dir));
    }
}
```

**Step 4:** PASS. **Step 5:** commit `feat(ipc): endpoint file with liveness check`.

---

### Task 4: Supervisor launcher

`ensure_supervisor(state_dir, exe, timeout)`: reuse a live supervisor; otherwise launch `exe` detached (no console window, own process group, break away from the parent's job object when allowed so it outlives the UI), and wait for a live endpoint. The happy path is exercised for real in Task 9 against the real binary.

**As built (review fixes, 2026-11-22).** The sketch below differs from `launcher.rs` as built:
- **No stale-file delete.** The launcher never deletes the endpoint file. A file that does not read as live may be one a concurrent launch's supervisor wrote a moment ago, or a live one that failed to read once (an antivirus sharing violation); deleting it left that supervisor running, holding the instance lock, and unreachable for good (`stop` said "not running", every later `run` failed after `LOCK_WAIT`). The supervisor `run` replaces a stale file itself while it holds the lock (Task 9). The test `stale_endpoint_file_is_removed_before_launch` became `stale_endpoint_file_is_left_for_the_new_supervisor_to_replace`; the replacement itself is tested in Task 9 (`launcher_starts_a_new_supervisor_when_the_recorded_one_died`).
- **Timeouts.** `launcher::LOCK_WAIT` (20 s: how long `run` waits for the lock of a supervisor that is starting or shutting down) and `launcher::DEFAULT_READY_TIMEOUT` (= `LOCK_WAIT` + 5 s = 25 s), the `timeout` callers should pass, so a launch during a previous supervisor's ~9 s shutdown reports the new supervisor's own outcome, not a launcher timeout.
- The child is started with `CreateProcessW` and a `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` (`launcher/win.rs`), so it inherits only its three stdio handles; its stderr is appended to `supervisor.log`; if it exits before it is ready, the error says so (exit code + log path) at once, unless a concurrent launch's supervisor is live, which is then returned.
- **No lingering losers.** If another supervisor is live but the one this launcher started is still running (starting, or waiting for the lock), the launcher waits for its own to exit (it does, once it sees the live one) before returning the live endpoint. Returned earlier, the loser would take over, unasked, as soon as the live one was stopped.

**Files:**
- Create: `crates/kaava-ipc/src/launcher.rs`
- Modify: `crates/kaava-ipc/src/lib.rs` — `pub mod launcher;`
- Test: `crates/kaava-ipc/tests/launcher.rs`

**Step 1: Failing tests**

```rust
use std::{net::TcpListener, path::Path, time::Duration};

use kaava_ipc::{Endpoint, endpoint, launcher::ensure_supervisor};

const NO_SUCH_EXE: &str = r"C:\definitely\not\here\kaava-supervisor.exe";

#[test]
fn reuses_live_supervisor_without_spawning() {
    let dir = tempfile::tempdir().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ep = Endpoint { port: listener.local_addr().unwrap().port(), token: "t".into(), pid: 1 };
    endpoint::write(dir.path(), &ep).unwrap();
    // A spawn attempt would fail (bogus exe), so Ok proves no spawn happened.
    let got = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1));
    assert_eq!(got, Ok(ep));
}

#[test]
fn missing_executable_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let err = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1)).unwrap_err();
    assert!(err.contains("failed to start supervisor"), "{err}");
}

#[test]
fn stale_endpoint_file_is_removed_before_launch() {
    let dir = tempfile::tempdir().unwrap();
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // closed immediately
    endpoint::write(dir.path(), &Endpoint { port, token: "old".into(), pid: 1 }).unwrap();
    let _ = ensure_supervisor(dir.path(), Path::new(NO_SUCH_EXE), Duration::from_secs(1));
    assert!(!endpoint::endpoint_path(dir.path()).exists());
}
```

**Step 2:** `cargo test -p kaava-ipc --test launcher` → FAIL (compile).

**Step 3: Implement**

```rust
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::endpoint::{self, Endpoint};

pub fn ensure_supervisor(state_dir: &Path, exe: &Path, timeout: Duration) -> Result<Endpoint, String> {
    if let Some(ep) = endpoint::read_live(state_dir) {
        return Ok(ep);
    }
    let _ = fs::remove_file(endpoint::endpoint_path(state_dir));
    fs::create_dir_all(state_dir).map_err(|e| format!("cannot create {}: {e}", state_dir.display()))?;
    spawn_detached(exe, state_dir)
        .map_err(|e| format!("failed to start supervisor {}: {e}", exe.display()))?;

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(ep) = endpoint::read_live(state_dir) {
            return Ok(ep);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!(
        "supervisor did not become ready within {timeout:?}; see {}",
        state_dir.join("supervisor.log").display()
    ))
}

fn spawn_detached(exe: &Path, state_dir: &Path) -> std::io::Result<()> {
    let log = fs::File::create(state_dir.join("supervisor.log"))?;
    let mut cmd = Command::new(exe);
    cmd.env("KAAVA_STATE_DIR", state_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log));

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Breakaway lets the supervisor outlive a parent job (e.g. a terminal that kills its job on close).
        // It fails with ACCESS_DENIED when the job forbids breakaway; retry without it.
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        if cmd.spawn().is_ok() {
            return Ok(());
        }
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn().map(|_| ())
}
```

Note: with a missing exe, the first spawn fails, the retry fails with NotFound, and the `Err` propagates — which is what `missing_executable_is_reported` asserts.

**Step 4:** PASS (3 tests). **Step 5:** commit `feat(ipc): detached supervisor launcher`.

---

### Task 5: Supervisor crate + scrollback ring buffer

**Files:**
- Create: `crates/kaava-supervisor/Cargo.toml`
- Create: `crates/kaava-supervisor/src/lib.rs`
- Create: `crates/kaava-supervisor/src/scrollback.rs` (tests inline)
- Modify: root `Cargo.toml` — re-add `crates/kaava-supervisor` to members

`Cargo.toml`
```toml
[package]
name = "kaava-supervisor"
version.workspace = true
edition.workspace = true

[dependencies]
kaava-ipc = { path = "../kaava-ipc" }
anyhow.workspace = true
futures-util.workspace = true
portable-pty.workspace = true
serde_json.workspace = true
tokio.workspace = true
tokio-tungstenite.workspace = true
uuid.workspace = true

[dev-dependencies]
tempfile.workspace = true
```

`src/lib.rs`
```rust
pub mod programs;
pub mod pty;
pub mod scrollback;
pub mod server;
pub mod session;
```
(Create the other modules as empty files for now so the crate compiles.)

**Step 1: Failing tests** (`scrollback.rs`)

```rust
#[cfg(test)]
mod tests {
    use super::Scrollback;

    #[test]
    fn keeps_everything_under_capacity() {
        let mut s = Scrollback::new(8);
        s.push(b"abc");
        s.push(b"de");
        assert_eq!(s.snapshot(), b"abcde");
    }

    #[test]
    fn exactly_at_capacity_drops_nothing() {
        let mut s = Scrollback::new(4);
        s.push(b"abcd");
        assert_eq!(s.snapshot(), b"abcd");
    }

    #[test]
    fn one_over_capacity_drops_exactly_the_oldest_byte() {
        let mut s = Scrollback::new(4);
        s.push(b"abcd");
        s.push(b"e");
        assert_eq!(s.snapshot(), b"bcde");
    }

    #[test]
    fn single_push_larger_than_capacity_keeps_its_tail() {
        let mut s = Scrollback::new(3);
        s.push(b"xy");
        s.push(b"123456");
        assert_eq!(s.snapshot(), b"456");
    }

    #[test]
    #[should_panic]
    fn zero_capacity_is_a_bug() {
        Scrollback::new(0);
    }
}
```

**Step 2:** `cargo test -p kaava-supervisor scrollback` → FAIL.

**Step 3: Implement**

```rust
use std::collections::VecDeque;

/// Bounded byte history of a PTY's output, replayed to clients on attach.
pub struct Scrollback {
    buf: VecDeque<u8>,
    cap: usize,
}

impl Scrollback {
    pub fn new(cap: usize) -> Self {
        assert!(cap > 0, "scrollback capacity must be positive");
        Self { buf: VecDeque::with_capacity(cap.min(64 * 1024)), cap }
    }

    pub fn push(&mut self, data: &[u8]) {
        if data.len() >= self.cap {
            self.buf.clear();
            self.buf.extend(&data[data.len() - self.cap..]);
            return;
        }
        let overflow = (self.buf.len() + data.len()).saturating_sub(self.cap);
        self.buf.drain(..overflow);
        self.buf.extend(data);
    }

    pub fn snapshot(&self) -> Vec<u8> {
        self.buf.iter().copied().collect()
    }
}
```

**Step 4:** PASS. **Step 5:** commit `feat(supervisor): scrollback ring buffer`.

---

### Task 5b: Fresh per-session environment (native parity)

Build each session's environment from the user's current Windows profile (`CreateEnvironmentBlock` on our own token) instead of inheriting the supervisor's. This crate is Windows-only for now.

**Files:**
- Modify: `crates/kaava-supervisor/Cargo.toml` — add
  ```toml
  [target.'cfg(windows)'.dependencies]
  windows-sys = { version = "0.61", features = ["Win32_Foundation", "Win32_Security", "Win32_System_Environment", "Win32_System_Threading"] }
  ```
- Create: `crates/kaava-supervisor/src/environment.rs` (unit tests inline)
- Modify: `crates/kaava-supervisor/src/lib.rs` — `pub mod environment;`
- Test: `crates/kaava-supervisor/tests/environment.rs`

**Step 1: Failing tests**

Inline in `environment.rs`:
```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn block(entries: &[&str]) -> Vec<u16> {
        let mut b: Vec<u16> = Vec::new();
        for e in entries {
            b.extend(e.encode_utf16());
            b.push(0);
        }
        b.push(0);
        b
    }

    fn pairs(v: &[(OsString, OsString)]) -> Vec<(String, String)> {
        v.iter().map(|(k, v)| (k.to_string_lossy().into(), v.to_string_lossy().into())).collect()
    }

    #[test]
    fn parses_entries_and_keeps_equals_signs_in_values() {
        let got = parse_env_block(&block(&["A=1", "OPTS=x=y", "=C:=C:\\work"]));
        assert_eq!(
            pairs(&got),
            vec![
                ("A".into(), "1".into()),
                ("OPTS".into(), "x=y".into()),
                ("=C:".into(), "C:\\work".into()),
            ]
        );
    }

    #[test]
    fn empty_block_has_no_entries() {
        assert!(parse_env_block(&[0, 0]).is_empty());
    }

    #[test]
    fn lookup_is_case_insensitive_like_windows() {
        let env = parse_env_block(&block(&["Path=C:\\bin"]));
        assert_eq!(get(&env, "PATH"), Some(OsString::from("C:\\bin")));
        assert_eq!(get(&env, "PATHEXT"), None);
    }
}
```

`tests/environment.rs`:
```rust
use std::process::Command;

use kaava_supervisor::environment::{get, user_environment};

#[test]
fn session_environment_comes_from_the_profile_not_this_process() {
    let env = user_environment().expect("CreateEnvironmentBlock");
    // cargo sets this for the test process; a fresh profile environment must not contain it.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    assert_eq!(get(&env, "CARGO_MANIFEST_DIR"), None, "process-only variable leaked into session env");
    // Same user, so the profile directory must match.
    assert_eq!(get(&env, "USERPROFILE"), std::env::var_os("USERPROFILE"));
}

#[test]
fn session_path_contains_the_users_registry_path_entries() {
    let env = user_environment().unwrap();
    let path = get(&env, "PATH").expect("PATH present").to_string_lossy().to_lowercase();
    // Independent source: ask .NET for the user-scope PATH stored in the registry.
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "[Environment]::GetEnvironmentVariable('Path','User')"])
        .output()
        .unwrap();
    let user_path = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
    for entry in user_path.split(';').filter(|e| !e.is_empty() && !e.contains('%')) {
        assert!(path.contains(entry.trim_end_matches('\\')), "PATH is missing user entry {entry:?}");
    }
}
```

**Step 2:** `cargo test -p kaava-supervisor environment` → FAIL (compile).

**Step 3: Implement `environment.rs`**

```rust
//! Builds a new session's environment the way Windows Terminal does: fresh from the user's
//! profile (CreateEnvironmentBlock), not inherited from the supervisor process.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

pub type EnvVars = Vec<(OsString, OsString)>;

/// Parses a Windows environment block: UTF-16 `NAME=value\0` entries terminated by an extra `\0`.
/// Names may start with '=' (per-drive cwd entries), so the separator is the first '=' after index 0.
pub fn parse_env_block(block: &[u16]) -> EnvVars {
    let mut out = Vec::new();
    for entry in block.split(|&c| c == 0) {
        if entry.is_empty() {
            break;
        }
        let Some(eq) = entry.iter().skip(1).position(|&c| c == u16::from(b'=')).map(|p| p + 1) else {
            continue;
        };
        out.push((OsString::from_wide(&entry[..eq]), OsString::from_wide(&entry[eq + 1..])));
    }
    out
}

/// Case-insensitive lookup, matching Windows semantics.
pub fn get(env: &EnvVars, name: &str) -> Option<OsString> {
    env.iter()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

/// The current user's environment as Windows would give a freshly logged-on process.
pub fn user_environment() -> std::io::Result<EnvVars> {
    use core::ffi::c_void;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{TOKEN_DUPLICATE, TOKEN_QUERY},
        System::{
            Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };

    // SAFETY: standard Win32 calls; every handle/block is released on all paths, and the
    // block is read only up to its documented double-NUL terminator.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut block: *mut c_void = std::ptr::null_mut();
        let ok = CreateEnvironmentBlock(&mut block, token, 0);
        let err = std::io::Error::last_os_error();
        CloseHandle(token);
        if ok == 0 {
            return Err(err);
        }
        let ptr = block as *const u16;
        let mut len = 0usize;
        while !(*ptr.add(len) == 0 && *ptr.add(len + 1) == 0) {
            len += 1;
        }
        let vars = parse_env_block(std::slice::from_raw_parts(ptr, len + 2));
        DestroyEnvironmentBlock(block);
        Ok(vars)
    }
}
```

**Step 4:** PASS (5 tests). **Step 5:** commit `feat(supervisor): fresh per-session environment from the user profile`.

---

### Task 6: Program resolution (Claude Code, shell, cwd)

npm installs Claude Code as `claude.cmd` → `node_modules\@anthropic-ai\claude-code\bin\claude.exe`. Launching through the `.cmd` puts `cmd.exe` between ConPTY and Claude, so Ctrl+C produces "Terminate batch job (Y/N)?". Resolve to the native exe. `KAAVA_CLAUDE_PATH` overrides.

**Files:**
- Create: `crates/kaava-supervisor/src/programs.rs` (tests inline)
- Create: `crates/kaava-supervisor/src/pty.rs` — just the `SpawnSpec` struct for now:

```rust
use std::path::PathBuf;

use crate::environment::EnvVars;

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub cols: u16,
    pub rows: u16,
    /// `Some`: the exact environment (normal sessions — built by `spawn_spec`).
    /// `None`: inherit the supervisor's (tests only).
    pub env: Option<EnvVars>,
}
```

**Step 1: Failing tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, fs};

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"").unwrap();
    }

    fn native_under(dir: &Path) -> PathBuf {
        dir.join("node_modules").join("@anthropic-ai").join("claude-code").join("bin").join("claude.exe")
    }

    fn path_of(dirs: &[&Path]) -> OsString {
        std::env::join_paths(dirs).unwrap()
    }

    #[test]
    fn npm_shim_resolves_to_the_native_exe_it_wraps() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.cmd"));
        touch(&native_under(npm.path()));
        assert_eq!(resolve_claude(&path_of(&[npm.path()]), None), Some(native_under(npm.path())));
    }

    #[test]
    fn shim_without_native_exe_is_not_a_match() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.cmd"));
        assert_eq!(resolve_claude(&path_of(&[npm.path()]), None), None);
    }

    #[test]
    fn earlier_path_entry_wins() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        touch(&first.path().join("claude.exe"));
        touch(&second.path().join("claude.cmd"));
        touch(&native_under(second.path()));
        let got = resolve_claude(&path_of(&[first.path(), second.path()]), None);
        assert_eq!(got, Some(first.path().join("claude.exe")));
    }

    #[test]
    fn existing_override_wins_and_missing_override_falls_back() {
        let npm = tempfile::tempdir().unwrap();
        touch(&npm.path().join("claude.exe"));
        let custom = tempfile::tempdir().unwrap();
        let custom_exe = custom.path().join("my-claude.exe");
        touch(&custom_exe);
        let path = path_of(&[npm.path()]);
        assert_eq!(resolve_claude(&path, Some(&custom_exe)), Some(custom_exe.clone()));
        let missing = custom.path().join("nope.exe");
        assert_eq!(resolve_claude(&path, Some(&missing)), Some(npm.path().join("claude.exe")));
    }

    #[test]
    fn spawn_spec_rejects_missing_working_directory() {
        let err = spawn_spec(Program::Shell, Some(r"C:\no\such\dir\kaava".into()), 80, 24).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn spawn_spec_uses_given_directory_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let spec = spawn_spec(Program::Shell, Some(dir.path().display().to_string()), 132, 41).unwrap();
        assert_eq!((spec.cwd.as_path(), spec.cols, spec.rows), (dir.path(), 132, 41));
    }

    #[test]
    fn spawn_spec_uses_fresh_profile_environment() {
        let spec = spawn_spec(Program::Shell, None, 80, 24).unwrap();
        let env = spec.env.expect("sessions must get an explicit environment");
        assert_eq!(crate::environment::get(&env, "CARGO_MANIFEST_DIR"), None);
        assert_eq!(spec.cwd, PathBuf::from(std::env::var_os("USERPROFILE").unwrap()), "blank cwd = home");
    }
}
```

**Step 2:** `cargo test -p kaava-supervisor programs` → FAIL.

**Step 3: Implement**

```rust
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

use kaava_ipc::Program;

use crate::{environment, pty::SpawnSpec};

pub fn find_on_path(path_var: &OsStr, file: &str) -> Option<PathBuf> {
    std::env::split_paths(path_var).map(|d| d.join(file)).find(|p| p.is_file())
}

/// Finds the native Claude Code executable (see module docs in the plan for why not the .cmd shim).
pub fn resolve_claude(path_var: &OsStr, override_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = override_path.filter(|p| p.is_file()) {
        return Some(p.to_path_buf());
    }
    for dir in std::env::split_paths(path_var) {
        let direct = dir.join("claude.exe");
        if direct.is_file() {
            return Some(direct);
        }
        if dir.join("claude.cmd").is_file() {
            let wrapped = dir
                .join("node_modules")
                .join("@anthropic-ai")
                .join("claude-code")
                .join("bin")
                .join("claude.exe");
            if wrapped.is_file() {
                return Some(wrapped);
            }
        }
    }
    None
}

pub fn spawn_spec(program: Program, cwd: Option<String>, cols: u16, rows: u16) -> Result<SpawnSpec, String> {
    // Fresh from the user's profile, so programs are resolved against the *current* PATH.
    let env = environment::user_environment().map_err(|e| format!("cannot build session environment: {e}"))?;
    let cwd = match cwd.filter(|c| !c.trim().is_empty()) {
        Some(c) => {
            let p = PathBuf::from(c.trim());
            if !p.is_dir() {
                return Err(format!("working directory does not exist: {c}"));
            }
            p
        }
        None => environment::get(&env, "USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")),
    };
    let path_var = environment::get(&env, "PATH").unwrap_or_default();
    let (exe, args) = match program {
        Program::Shell => (
            find_on_path(&path_var, "pwsh.exe").unwrap_or_else(|| PathBuf::from("powershell.exe")),
            vec!["-NoLogo".to_string()],
        ),
        Program::Claude => {
            let override_path = std::env::var_os("KAAVA_CLAUDE_PATH").map(PathBuf::from);
            let exe = resolve_claude(&path_var, override_path.as_deref()).ok_or_else(|| {
                "Claude Code CLI not found on PATH (set KAAVA_CLAUDE_PATH to claude.exe)".to_string()
            })?;
            (exe, Vec::new())
        }
    };
    Ok(SpawnSpec { program: exe, args, cwd, cols, rows, env: Some(env) })
}
```

**Step 4:** PASS (7 tests). **Step 5:** commit `feat(supervisor): resolve claude.exe behind npm shim; spawn specs`.

---

### Task 7: PTY sessions + session manager

Key invariants, each covered by a test:
1. The exit event is delivered **after** the final output bytes (the waiter closes the pseudoconsole, waits for the reader to drain, then reports exit).
2. Attach is atomic: snapshot + subscription are taken under one lock, so no bytes are lost or duplicated between replay and live output.
3. Exit codes are real (0 and non-zero); resize changes the console width the child sees; `\x03` interrupts; kill terminates.

**Files:**
- Modify: `crates/kaava-supervisor/src/pty.rs`
- Create: `crates/kaava-supervisor/src/session.rs`
- Test: `crates/kaava-supervisor/tests/pty_session.rs`

**Step 1: Failing tests** — `tests/pty_session.rs`

```rust
use std::time::{Duration, Instant};

use kaava_ipc::Program;
use kaava_supervisor::{
    pty::SpawnSpec,
    session::{Attachment, Event, SessionManager},
};
use tokio::time::timeout_at;

const T: Duration = Duration::from_secs(30);

fn spec(program: &str, args: &[&str]) -> SpawnSpec {
    SpawnSpec {
        program: program.into(),
        args: args.iter().map(|s| s.to_string()).collect(),
        cwd: std::env::temp_dir(),
        cols: 80,
        rows: 24,
        env: None,
    }
}

/// Accumulates a session's output (snapshot first, then live events).
struct Collector {
    att: Attachment,
    buf: String,
    cursor: usize,
}

impl Collector {
    fn new(att: Attachment) -> Self {
        let buf = String::from_utf8_lossy(&att.snapshot).into_owned();
        Self { att, buf, cursor: 0 }
    }

    /// Waits until `needle` appears after the previous match.
    async fn until_contains(&mut self, needle: &str) {
        let deadline = tokio::time::Instant::now() + T;
        loop {
            if let Some(pos) = self.buf[self.cursor..].find(needle) {
                self.cursor += pos + needle.len();
                return;
            }
            match timeout_at(deadline, self.att.events.recv()).await {
                Ok(Some(Event::Output(_, b))) => self.buf.push_str(&String::from_utf8_lossy(&b)),
                Ok(Some(Event::Exited(_, code))) => panic!("exited ({code:?}) before {needle:?}; output:\n{}", self.buf),
                Ok(None) => panic!("event channel closed; output:\n{}", self.buf),
                Err(_) => panic!("timed out waiting for {needle:?}; output:\n{}", self.buf),
            }
        }
    }

    /// Waits for the exit event; returns (all output seen before it, exit code).
    async fn until_exit(&mut self, limit: Duration) -> (String, Option<u32>) {
        if !self.att.info.alive {
            return (self.buf.clone(), self.att.info.exit_code);
        }
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            match timeout_at(deadline, self.att.events.recv()).await {
                Ok(Some(Event::Output(_, b))) => self.buf.push_str(&String::from_utf8_lossy(&b)),
                Ok(Some(Event::Exited(_, code))) => return (self.buf.clone(), code),
                Ok(None) => panic!("event channel closed; output:\n{}", self.buf),
                Err(_) => panic!("timed out waiting for exit; output:\n{}", self.buf),
            }
        }
    }
}

fn start(m: &SessionManager, s: SpawnSpec) -> (u32, Collector) {
    let info = m.spawn(Program::Shell, s).expect("spawn");
    let att = m.attach(info.session_id).expect("attach");
    (info.session_id, Collector::new(att))
}

#[tokio::test]
async fn final_output_arrives_before_exit_event_and_exit_code_zero() {
    let m = SessionManager::new(1 << 20);
    let (_, mut c) = start(&m, spec("cmd.exe", &["/c", "echo kaava-pty-marker"]));
    let (out, code) = c.until_exit(T).await;
    assert!(out.contains("kaava-pty-marker"), "output before exit: {out:?}");
    assert_eq!(code, Some(0));
}

#[tokio::test]
async fn non_zero_exit_code_is_reported() {
    let m = SessionManager::new(1 << 20);
    let (_, mut c) = start(&m, spec("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", "exit 7"]));
    assert_eq!(c.until_exit(T).await.1, Some(7));
}

#[tokio::test]
async fn resize_changes_the_width_the_child_sees() {
    let m = SessionManager::new(1 << 20);
    let (id, mut c) = start(&m, spec("powershell.exe", &["-NoLogo", "-NoProfile"]));
    m.write(id, b"'W=' + [Console]::WindowWidth\r").unwrap();
    c.until_contains("W=80").await;
    m.resize(id, 132, 40).unwrap();
    m.write(id, b"'W=' + [Console]::WindowWidth\r").unwrap();
    c.until_contains("W=132").await;
    m.kill(id).unwrap();
}

#[tokio::test]
async fn ctrl_c_byte_interrupts_the_foreground_process() {
    let m = SessionManager::new(1 << 20);
    let (id, mut c) = start(
        &m,
        spec("powershell.exe", &["-NoProfile", "-Command", "Write-Output ('rea'+'dy'); Start-Sleep -Seconds 60"]),
    );
    c.until_contains("ready").await;
    let sent = Instant::now();
    m.write(id, b"\x03").unwrap();
    c.until_exit(Duration::from_secs(10)).await; // panics if ^C did not interrupt the 60 s sleep
    assert!(sent.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn kill_ends_session_then_second_kill_removes_it() {
    let m = SessionManager::new(1 << 20);
    let (id, mut c) = start(&m, spec("powershell.exe", &["-NoLogo", "-NoProfile"]));
    m.kill(id).unwrap();
    c.until_exit(T).await;
    let listed = m.list().into_iter().find(|s| s.session_id == id).expect("still listed after exit");
    assert!(!listed.alive);
    let err = m.write(id, b"x").unwrap_err().to_string();
    assert!(err.contains("exited"), "{err}");
    m.kill(id).unwrap();
    assert!(m.list().iter().all(|s| s.session_id != id), "second kill must remove the exited session");
}

#[tokio::test]
async fn reattach_replays_history_from_scrollback() {
    let m = SessionManager::new(1 << 20);
    let (id, mut first) = start(&m, spec("powershell.exe", &["-NoLogo", "-NoProfile"]));
    m.write(id, b"Write-Output ('kaava-' + 'replay')\r").unwrap();
    first.until_contains("kaava-replay").await;
    m.detach(id, first.att.subscriber);
    drop(first);

    let second = m.attach(id).unwrap();
    assert!(String::from_utf8_lossy(&second.snapshot).contains("kaava-replay"));
    m.kill(id).unwrap();
}

#[test]
fn unknown_session_is_an_error() {
    let m = SessionManager::new(1024);
    assert!(m.attach(999).is_err());
    assert!(m.write(999, b"x").is_err());
    assert!(m.resize(999, 80, 24).is_err());
    assert!(m.kill(999).is_err());
}
```

**Step 2:** `cargo test -p kaava-supervisor --test pty_session` → FAIL (compile).

**Step 3: Implement `pty.rs`** (keep `SpawnSpec` from Task 6)

```rust
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

// SpawnSpec as in Task 6 …

pub struct PtyHandles {
    master: Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

impl PtyHandles {
    pub fn write(&self, data: &[u8]) -> Result<()> {
        let mut w = self.writer.lock().unwrap();
        w.write_all(data)?;
        w.flush()?;
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        let guard = self.master.lock().unwrap();
        let master = guard.as_ref().ok_or_else(|| anyhow!("session has exited"))?;
        master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
    }

    pub fn kill(&self) -> Result<()> {
        self.killer.lock().unwrap().kill().context("failed to kill process")
    }
}

/// Starts `spec` in a new pseudoconsole. `on_output` runs on a reader thread for every chunk;
/// `on_exit` runs exactly once, only after the reader has drained all output.
pub fn spawn<O, E>(spec: &SpawnSpec, mut on_output: O, on_exit: E) -> Result<PtyHandles>
where
    O: FnMut(&[u8]) + Send + 'static,
    E: FnOnce(Option<u32>) + Send + 'static,
{
    let pair = native_pty_system()
        .openpty(PtySize { rows: spec.rows, cols: spec.cols, pixel_width: 0, pixel_height: 0 })
        .context("openpty")?;
    let mut cmd = CommandBuilder::new(&spec.program);
    for a in &spec.args {
        cmd.arg(a);
    }
    cmd.cwd(&spec.cwd);
    if let Some(env) = &spec.env {
        cmd.env_clear();
        for (k, v) in env {
            cmd.env(k, v);
        }
    }
    // No TERM: Windows Terminal doesn't set it, and setting it changes Git-for-Windows tools (less, vim).
    cmd.env("COLORTERM", "truecolor");
    cmd.env("TERM_PROGRAM", "kaava");
    cmd.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .with_context(|| format!("failed to start {}", spec.program.display()))?;
    drop(pair.slave);

    let killer = child.clone_killer();
    let mut reader = pair.master.try_clone_reader().context("pty reader")?;
    let writer = pair.master.take_writer().context("pty writer")?;
    let master = Arc::new(Mutex::new(Some(pair.master)));

    let (drained_tx, drained_rx) = mpsc::channel::<()>();
    std::thread::Builder::new().name("pty-reader".into()).spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => on_output(&buf[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        let _ = drained_tx.send(());
    })?;

    let master_for_waiter = Arc::clone(&master);
    std::thread::Builder::new().name("pty-waiter".into()).spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        // Closing the pseudoconsole makes ConPTY flush and the reader hit EOF.
        let closed = master_for_waiter.lock().unwrap().take();
        drop(closed);
        // Bounded so a misbehaving pipe can never swallow the exit event.
        let _ = drained_rx.recv_timeout(Duration::from_secs(3));
        on_exit(code);
    })?;

    Ok(PtyHandles { master, writer: Mutex::new(writer), killer: Mutex::new(killer) })
}
```

**Step 3b: Implement `session.rs`**

```rust
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
};

use anyhow::{Result, anyhow};
use kaava_ipc::{Program, SessionId, SessionInfo};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    pty::{self, PtyHandles, SpawnSpec},
    scrollback::Scrollback,
};

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Output(SessionId, Arc<[u8]>),
    Exited(SessionId, Option<u32>),
}

pub struct Attachment {
    pub info: SessionInfo,
    pub snapshot: Vec<u8>,
    pub events: UnboundedReceiver<Event>,
    pub subscriber: u64,
}

struct Session {
    info: SessionInfo,
    scrollback: Scrollback,
    subscribers: HashMap<u64, UnboundedSender<Event>>,
    handles: Option<Arc<PtyHandles>>,
}

impl Session {
    fn broadcast(&mut self, ev: Event) {
        self.subscribers.retain(|_, tx| tx.send(ev.clone()).is_ok());
    }
}

type Sessions = Arc<Mutex<HashMap<SessionId, Session>>>;

pub struct SessionManager {
    sessions: Sessions,
    next_id: AtomicU32,
    next_subscriber: AtomicU64,
    scrollback_cap: usize,
}

impl SessionManager {
    pub fn new(scrollback_cap: usize) -> Self {
        Self {
            sessions: Arc::default(),
            next_id: AtomicU32::new(1),
            next_subscriber: AtomicU64::new(1),
            scrollback_cap,
        }
    }

    pub fn spawn(&self, program: Program, spec: SpawnSpec) -> Result<SessionInfo> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let label = match program {
            Program::Claude => "Claude Code",
            Program::Shell => "Shell",
        };
        let info = SessionInfo { session_id: id, title: format!("S{id:02} · {label}"), program, alive: true, exit_code: None };
        // Registered before the PTY starts so the very first output byte has somewhere to go.
        self.sessions.lock().unwrap().insert(
            id,
            Session {
                info: info.clone(),
                scrollback: Scrollback::new(self.scrollback_cap),
                subscribers: HashMap::new(),
                handles: None,
            },
        );

        let on_output = {
            let sessions = Arc::clone(&self.sessions);
            move |bytes: &[u8]| {
                if let Some(s) = sessions.lock().unwrap().get_mut(&id) {
                    s.scrollback.push(bytes);
                    s.broadcast(Event::Output(id, Arc::from(bytes)));
                }
            }
        };
        let on_exit = {
            let sessions = Arc::clone(&self.sessions);
            move |code: Option<u32>| {
                let released = {
                    let mut map = sessions.lock().unwrap();
                    map.get_mut(&id).and_then(|s| {
                        s.info.alive = false;
                        s.info.exit_code = code;
                        s.broadcast(Event::Exited(id, code));
                        s.handles.take()
                    })
                };
                drop(released); // outside the lock
            }
        };

        match pty::spawn(&spec, on_output, on_exit) {
            Ok(handles) => {
                if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
                    if s.info.alive {
                        s.handles = Some(Arc::new(handles));
                    }
                }
                Ok(info)
            }
            Err(e) => {
                self.sessions.lock().unwrap().remove(&id);
                Err(e)
            }
        }
    }

    /// Snapshot and subscription are taken under one lock: nothing lost, nothing duplicated.
    pub fn attach(&self, id: SessionId) -> Result<Attachment> {
        let mut map = self.sessions.lock().unwrap();
        let s = map.get_mut(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        let (tx, rx) = unbounded_channel();
        let subscriber = self.next_subscriber.fetch_add(1, Ordering::SeqCst);
        s.subscribers.insert(subscriber, tx);
        Ok(Attachment { info: s.info.clone(), snapshot: s.scrollback.snapshot(), events: rx, subscriber })
    }

    pub fn detach(&self, id: SessionId, subscriber: u64) {
        if let Some(s) = self.sessions.lock().unwrap().get_mut(&id) {
            s.subscribers.remove(&subscriber);
        }
    }

    fn handles(&self, id: SessionId) -> Result<Arc<PtyHandles>> {
        let map = self.sessions.lock().unwrap();
        let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
        s.handles.clone().ok_or_else(|| anyhow!("session {id} has exited"))
    }

    pub fn write(&self, id: SessionId, data: &[u8]) -> Result<()> {
        self.handles(id)?.write(data)
    }

    pub fn resize(&self, id: SessionId, cols: u16, rows: u16) -> Result<()> {
        self.handles(id)?.resize(cols, rows)
    }

    /// Kills a live session; removes an exited one.
    pub fn kill(&self, id: SessionId) -> Result<()> {
        let handles = {
            let mut map = self.sessions.lock().unwrap();
            let s = map.get(&id).ok_or_else(|| anyhow!("no session {id}"))?;
            if !s.info.alive {
                map.remove(&id);
                return Ok(());
            }
            s.handles.clone()
        };
        match handles {
            Some(h) => h.kill(),
            None => Ok(()), // exiting right now; the exit event is on its way
        }
    }

    pub fn kill_all(&self) {
        let all: Vec<_> = self.sessions.lock().unwrap().values().filter_map(|s| s.handles.clone()).collect();
        for h in all {
            let _ = h.kill();
        }
    }

    pub fn list(&self) -> Vec<SessionInfo> {
        let mut v: Vec<_> = self.sessions.lock().unwrap().values().map(|s| s.info.clone()).collect();
        v.sort_by_key(|s| s.session_id);
        v
    }
}
```

**Step 4:** `cargo test -p kaava-supervisor --test pty_session` → PASS (7 tests). If `ctrl_c_byte_interrupts…` fails, investigate before adjusting — Ctrl+C reaching Claude is a hard requirement (use @superpowers:systematic-debugging).

**Step 5:** commit `feat(supervisor): ConPTY sessions with ordered exit, atomic attach, scrollback replay`.

**As built: sessions under the bundled OpenConsole 1.25, kitty flags, queries (2026-11-23).**
- **The console host.** `dll_search::load_conpty` (called by `pty::spawn`, and by `main` at startup so `supervisor.log` names the host) hardens DLL search as before, then loads `conpty.dll` **by full path** from the supervisor's own directory, so portable-pty's later bare-name `LoadLibrary("conpty.dll")` gets that module (a loaded module's name wins whatever directory it came from) and nothing is searched for. Only if `OpenConsole.exe` is beside it: `conpty.dll` would otherwise fall back to the inbox conhost silently (microsoft/terminal `winconpty.cpp`). `ConsoleHost::{Bundled, Inbox}` reports the outcome. The files get there from `build.rs` (SHA-256 checked, copied into `target/<profile>/`, an identical copy left alone so a running supervisor never blocks a build). **Tests**: cargo's current layout builds each test binary into a directory of its own (`build/<pkg>/<hash>/out`), which no build script can know; tests that host sessions in-process call `dll_search::use_conpty_from(env!("KAAVA_CONPTY_VENDOR_DIR"))` first (`tests/common::bundled_conpty`, `pty_session.rs`), the crate's unit tests use the vendor directory by default, and tests that start the supervisor exe get the copy beside it. `dll_search` still permits only the application directory and System32 for bare names; the bundle is loaded by path, so the rule is unchanged. `tests/dll_search.rs` (no bundle beside the test binary, a working decoy `conpty.dll` first on PATH) proves the fallback is the inbox conhost (no `conpty.dll` module, a `conhost.exe` child), never the decoy; `tests/conpty_bundled.rs` (bundle chosen, the same decoy on PATH) proves the loaded module is the vendored file (its path and SHA-256, not the decoy's) and that the session's console host is that directory's `OpenConsole.exe`, with no `conhost.exe`.
- **Startup requests** (`pty::StartupRequests`, which replaces `CursorRequest`). OpenConsole opens every session with `ESC[1t ESC[6n ESC[c ESC[?1004h ESC[?9001h` and starts the child only once DA1 is answered (about a second otherwise; the inbox conhost sends only the CPR). The supervisor answers both, CPR `ESC[1;1R` and DA1 `ESC[?1;2c` (xterm.js's reply, without attribute 28 so OpenConsole never uses DECCRA, which xterm.js lacks), each once, in the order asked, and removes both from the stream so no client answers them again; robust to any chunk split, giving up (and releasing what it held) after the first 4 KiB. `ESC[1t` asks nothing and stays (xterm.js ignores it).
- **Kitty flags** (`vt.rs`, `Session::deliver`). Every delivered batch is scanned (memchr to the next ESC; a small VT parser that follows CSI, skips OSC/DCS/SOS/PM/APC strings, and keeps its state across chunks) for `CSI = f;m u`, `CSI > f u`, `CSI < n u`, `CSI ? u`, `CSI ? 1049/1047/47 h/l` and RIS. `KittyFlags` is WT's `TerminalInput` stack: main and alternate stacks of at most 8 (a push onto a full one drops the oldest), the alternate one emptied on leaving the alternate screen, both by RIS, flags masked to 31, parameters clamped and truncated as WT's parser does. A change splits the batch right after the sequence and goes to subscribers as `Event::Kitty` in the stream; an attachment starts with the flags as of the end of its snapshot (`Attachment::kitty_flags`). Scanning at delivery (not at read) keeps the flags in step with what the scrollback and the replay hold.
- **Queries while detached** (the policy). Under OpenConsole the host no longer answers DA1, DECRQM or CPR: the terminal must. Each query gets exactly one reply: **a query in output that reaches a live subscriber is that client's to answer; one that reaches none (no client attached, or only overrun ones) is answered by the supervisor at once**: DA1 `ESC[?1;2c`, kitty `ESC[?flags u` (the flags at the query's point in the stream), DECRQM `ESC[?Ps;0$y` / `ESC[Ps;0$y` ("not recognized": the supervisor keeps no mode state). Delivery and attach both run under the `sessions` lock, so a batch is either in the snapshot a client attaches with (clients never answer replays) or in its live stream. Replies owed before `spawn` has stored the writer wait for it (up to 4 KiB). Not covered, by design: **CPR** (it needs the screen: a detached session's CPR waits for a client; Phase 1, headless VT state); output a client receives but never parses (it detaches or disconnects with the query queued or in flight: the app's own timeout applies, as with a terminal closed mid-query); and with several clients attached, each answers. DA2, XTVERSION and OSC colour queries are not answered while detached.
- **What changed under OpenConsole** (all of `cargo test --workspace` passes under it; numbers in Task 12's last "As built"; every `pty_session` and `shutdown_race` test was timed under both hosts):
  - **Startup** waits for DA1 (above): unanswered, a session took 1198 ms to its first prompt; answered, 185 ms (inbox: 188 ms).
  - **The opening sequence** is `ESC[1t ESC[6n ESC[c ESC[?1004h ESC[?9001h` (inbox: `ESC[?9001h ESC[?1004h ESC[6n`): focus reports and win32-input-mode come in the other order, which nothing depends on. An app that changes its console input mode makes OpenConsole send `ESC[?9001l` immediately followed by `ESC[?9001h` (Claude Code does, at startup); the frontend applies both in order, so win32-input-mode stays on (and with kitty flags set it is not used anyway).
  - **Terminal queries reach the terminal** (DA1, DECRQM, CPR, kitty's): the inbox conhost answered DA1 and DECRQM itself. Hence the query policy above, and replays are now always guarded in the frontend.
  - **A program killed while it is still starting, and which ignores CTRL_CLOSE_EVENT**, now lives until the supervisor terminates it after the 3 s close grace (`kill_all_ends_and_waits_for_a_session_that_is_still_starting`: 0.28 s → 3.3 s; `a_spawn_racing_shutdown_never_outlives_serve`: 13 s → 22 s). The inbox conhost tore such a program down at once. That is the designed bound (`CLOSE_GRACE`), and the test still proves nothing outlives `kill_all`. A program that handles the close (or is killed after it started) closes as before: graceful close (`kill_closes_the_console_so_the_program_can_shut_down_cleanly`, 0.25 s both), the reader drain before `Exited`, and `kill_all`'s parallel close are unchanged. ClosePseudoConsole on OpenConsole 1.25 does not block until the host has drained (as the inbox one could); the close already ran on a thread of its own and the reader drains to EOF either way, so nothing depended on it blocking (the drain and ordered-exit tests pass unchanged).
  - **Unchanged**: Ctrl+C (the raw `^C` byte, and the win32 key record, which a new test sends with Ctrl+Break's: CTRL_C_EVENT and CTRL_BREAK_EVENT both reach the session's process, `ctrl_c_and_ctrl_break_key_records_raise_their_console_events`, helper `kaava-test-ctrl-report`), the environment and `TERM_PROGRAM`/`COLORTERM` checks, resize (2.1 s against 1.6 s for the test, within its polling), exit codes and the scrollback replay.
  - **Review fixes (2026-11-23).** DLL search is now System32 only (`harden_dll_search`): a `conpty.dll` beside the exe without its `OpenConsole.exe` was reported as "inbox" by `load_conpty` but still loaded by portable-pty's bare-name `LoadLibrary` through the application directory (it then started the inbox conhost itself); now it is never loaded (`tests/conpty_half_bundle.rs`, seen failing first; the bundle, loaded by full path, is still found by its module name: `conpty_bundled.rs` passes). The production path is tested: `supervisor_process::the_real_binarys_sessions_run_under_the_openconsole_beside_it` starts the real exe and checks its session's host is the `OpenConsole.exe` beside it, and the log line (a bogus `default_conpty_dir` fails it). `build.rs` copies the x64 bundle only for an x64 target, and warns otherwise.
  - **Mutation-checked**: each of 25 deliberate breaks fails a test (10 in `vt.rs`: stack eviction, pop clamp and default, alt-stack clearing, RIS, set on an empty stack, DA1 parameters, state across chunks, string skipping, 47/1047; 6 in `Session::deliver`: answering what a client received, never answering, no split, attach without flags, owed replies dropped, the flags at the wrong point; 3 in `StartupRequests`; 3 in `dll_search`: no OpenConsole check, bundle never loaded, search not hardened; the `kitty` feature not advertised; the Ctrl+C and Ctrl+Break records without Ctrl), and a vendored file with one byte flipped fails the build.
  - **With kitty flags set** (only while an app such as Claude Code asks), keys follow WT: Ctrl+C is `CSI 99;5u` and Ctrl+Break `CSI 3;5u`, delivered to the app as input, not as console control events, exactly as under Windows Terminal. With the flags at 0 (shells, and Claude Code once it exits and pops them), everything is win32-input-mode as before.

---

### Task 8: WebSocket server

**Files:**
- Create: `crates/kaava-supervisor/src/server.rs`
- Create: `crates/kaava-supervisor/tests/common/mod.rs`
- Test: `crates/kaava-supervisor/tests/server_e2e.rs`

**Step 1: Test client helper** — `tests/common/mod.rs`

```rust
#![allow(dead_code)]
use std::{collections::HashMap, time::Duration};

use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, ServerMsg, SessionId, decode_output};
use tokio::{net::TcpStream, time::timeout_at};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

pub const T: Duration = Duration::from_secs(30);

pub enum Frame {
    Msg(ServerMsg),
    Output(SessionId, Vec<u8>),
    Closed,
}

pub struct Client {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    output: HashMap<SessionId, String>,
    cursor: HashMap<SessionId, usize>,
}

impl Client {
    pub async fn connect_raw(port: u16) -> Self {
        let (ws, _) = connect_async(format!("ws://127.0.0.1:{port}")).await.expect("connect");
        Self { ws, output: HashMap::new(), cursor: HashMap::new() }
    }

    pub async fn connect(port: u16, token: &str) -> Self {
        let mut c = Self::connect_raw(port).await;
        c.send(&ClientMsg::Hello { token: token.into() }).await;
        c.expect(|m| matches!(m, ServerMsg::Welcome { .. })).await;
        c
    }

    pub async fn send(&mut self, m: &ClientMsg) {
        self.ws.send(Message::Text(serde_json::to_string(m).unwrap().into())).await.unwrap();
    }

    pub async fn next(&mut self) -> Frame {
        match tokio::time::timeout(T, self.ws.next()).await.expect("timed out waiting for a frame") {
            Some(Ok(Message::Text(t))) => Frame::Msg(serde_json::from_str(t.as_str()).unwrap()),
            Some(Ok(Message::Binary(b))) => {
                let (id, data) = decode_output(&b).expect("valid output frame");
                Frame::Output(id, data.to_vec())
            }
            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => Frame::Closed,
            Some(Ok(_)) => Box::pin(self.next()).await,
        }
    }

    /// Next server message matching `pred`; output frames seen meanwhile are buffered, not lost.
    pub async fn expect(&mut self, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let deadline = tokio::time::Instant::now() + T;
        loop {
            let frame = timeout_at(deadline, self.next()).await.expect("timed out in expect");
            match frame {
                Frame::Msg(m) if pred(&m) => return m,
                Frame::Msg(m) => {
                    if let ServerMsg::Error { message } = &m {
                        panic!("unexpected error from supervisor: {message}");
                    }
                }
                Frame::Output(id, data) => self.output.entry(id).or_default().push_str(&String::from_utf8_lossy(&data)),
                Frame::Closed => panic!("connection closed while waiting"),
            }
        }
    }

    /// Waits until `needle` appears in session `id`'s output after the previous match.
    pub async fn output_until(&mut self, id: SessionId, needle: &str) {
        let deadline = tokio::time::Instant::now() + T;
        loop {
            let seen = self.output.get(&id).map(String::as_str).unwrap_or("");
            let start = *self.cursor.get(&id).unwrap_or(&0);
            if let Some(pos) = seen[start..].find(needle) {
                self.cursor.insert(id, start + pos + needle.len());
                return;
            }
            match timeout_at(deadline, self.next()).await {
                Ok(Frame::Output(sid, data)) => self.output.entry(sid).or_default().push_str(&String::from_utf8_lossy(&data)),
                Ok(Frame::Msg(ServerMsg::Error { message })) => panic!("supervisor error: {message}"),
                Ok(Frame::Msg(_)) => {}
                Ok(Frame::Closed) => panic!("closed before {needle:?}; output: {seen}"),
                Err(_) => panic!("timed out waiting for {needle:?}; output: {seen}"),
            }
        }
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}
```

**Step 2: Failing tests** — `tests/server_e2e.rs`

```rust
mod common;

use std::sync::Arc;

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Program, ServerMsg};
use kaava_supervisor::{server::serve, session::SessionManager};
use tokio::{net::TcpListener, sync::Notify};

const TOKEN: &str = "secret";

async fn start() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let manager = Arc::new(SessionManager::new(1 << 20));
    tokio::spawn(serve(listener, TOKEN.into(), manager, Arc::new(Notify::new())));
    port
}

#[tokio::test]
async fn wrong_token_gets_unauthorized_and_is_disconnected() {
    let port = start().await;
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::Hello { token: "nope".into() }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized"),
        _ => panic!("expected an unauthorized error"),
    }
    assert!(matches!(c.next().await, Frame::Closed));
}

#[tokio::test]
async fn commands_before_hello_are_unauthorized() {
    let port = start().await;
    let mut c = Client::connect_raw(port).await;
    c.send(&ClientMsg::List).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert_eq!(message, "unauthorized"),
        _ => panic!("expected an unauthorized error"),
    }
}

#[tokio::test]
async fn spawn_in_missing_directory_reports_an_error() {
    let port = start().await;
    let mut c = Client::connect(port, TOKEN).await;
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: Some(r"C:\no\such\dir\kaava".into()), cols: 80, rows: 24 }).await;
    match c.next().await {
        Frame::Msg(ServerMsg::Error { message }) => assert!(message.contains("does not exist"), "{message}"),
        _ => panic!("expected an error"),
    }
}

#[tokio::test]
async fn session_outlives_its_client_and_replays_history_on_reattach() {
    let port = start().await;

    let mut a = Client::connect(port, TOKEN).await;
    a.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 100, rows: 30 }).await;
    let ServerMsg::Spawned { session } = a.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    a.send(&ClientMsg::Attach { session_id: id }).await;
    a.send(&ClientMsg::Input { session_id: id, data: "Write-Output ('kaava-' + 'e2e')\r".into() }).await;
    a.output_until(id, "kaava-e2e").await;
    // Native parity: the session sees Kaava's TERM_PROGRAM (concatenation keeps the echo from matching).
    a.send(&ClientMsg::Input { session_id: id, data: "Write-Output ('tp=' + $env:TERM_PROGRAM)\r".into() }).await;
    a.output_until(id, "tp=kaava").await;
    a.close().await;

    let mut b = Client::connect(port, TOKEN).await;
    b.send(&ClientMsg::List).await;
    let ServerMsg::Sessions { sessions } = b.expect(|m| matches!(m, ServerMsg::Sessions { .. })).await else { unreachable!() };
    assert!(sessions.iter().any(|s| s.session_id == id && s.alive), "{sessions:?}");

    b.send(&ClientMsg::Attach { session_id: id }).await;
    b.expect(|m| matches!(m, ServerMsg::Attached { .. })).await;
    b.output_until(id, "kaava-e2e").await; // replay only: b never sent input

    b.send(&ClientMsg::Kill { session_id: id }).await;
    let ServerMsg::Exited { session_id, .. } = b.expect(|m| matches!(m, ServerMsg::Exited { .. })).await else { unreachable!() };
    assert_eq!(session_id, id);
}
```

**Step 3:** `cargo test -p kaava-supervisor --test server_e2e` → FAIL (compile).

**Step 4: Implement `server.rs`**

```rust
use std::{collections::HashMap, sync::Arc};

use anyhow::{Result, anyhow, bail};
use futures_util::{SinkExt, StreamExt};
use kaava_ipc::{ClientMsg, ServerMsg, SessionId, encode_output};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{
        Notify,
        mpsc::{UnboundedSender, unbounded_channel},
    },
    task::JoinHandle,
};
use tokio_tungstenite::{accept_async, tungstenite::Message};

use crate::{
    programs,
    session::{Event, SessionManager},
};

fn text(m: &ServerMsg) -> Message {
    Message::Text(serde_json::to_string(m).expect("ServerMsg serializes").into())
}

/// Accepts clients until `shutdown` is notified, then kills all sessions and returns.
pub async fn serve(listener: TcpListener, token: Arc<str>, manager: Arc<SessionManager>, shutdown: Arc<Notify>) -> Result<()> {
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted?;
                let (token, manager, shutdown) = (token.clone(), manager.clone(), shutdown.clone());
                tokio::spawn(async move {
                    if let Err(e) = handle_conn(stream, token, manager, shutdown).await {
                        eprintln!("connection error: {e:#}");
                    }
                });
            }
            _ = shutdown.notified() => {
                manager.kill_all();
                return Ok(());
            }
        }
    }
}

async fn handle_conn(stream: TcpStream, token: Arc<str>, manager: Arc<SessionManager>, shutdown: Arc<Notify>) -> Result<()> {
    let ws = accept_async(stream).await?;
    let (mut sink, mut source) = ws.split();

    let authed = match source.next().await {
        Some(Ok(Message::Text(t))) => {
            matches!(serde_json::from_str::<ClientMsg>(t.as_str()), Ok(ClientMsg::Hello { token: got }) if *got == *token)
        }
        _ => false,
    };
    if !authed {
        let _ = sink.send(text(&ServerMsg::Error { message: "unauthorized".into() })).await;
        let _ = sink.close().await;
        return Ok(());
    }
    sink.send(text(&ServerMsg::Welcome { supervisor_version: env!("CARGO_PKG_VERSION").into() })).await?;

    // Single writer task: every outgoing frame goes through `out`, which preserves ordering
    // between the Attached message, the replay frame, and live output.
    let (out, mut out_rx) = unbounded_channel::<Message>();
    let writer = tokio::spawn(async move {
        while let Some(m) = out_rx.recv().await {
            if sink.send(m).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    let mut attached: HashMap<SessionId, (u64, JoinHandle<()>)> = HashMap::new();
    while let Some(frame) = source.next().await {
        let t = match frame {
            Ok(Message::Text(t)) => t,
            Ok(Message::Close(_)) | Err(_) => break,
            Ok(_) => continue,
        };
        let result = match serde_json::from_str::<ClientMsg>(t.as_str()) {
            Ok(m) => handle_msg(m, &manager, &out, &mut attached, &shutdown),
            Err(e) => Err(anyhow!("bad message: {e}")),
        };
        if let Err(e) = result {
            let _ = out.send(text(&ServerMsg::Error { message: format!("{e:#}") }));
        }
    }

    for (id, (sub, task)) in attached {
        manager.detach(id, sub);
        task.abort();
    }
    drop(out);
    let _ = writer.await;
    Ok(())
}

fn handle_msg(
    msg: ClientMsg,
    manager: &Arc<SessionManager>,
    out: &UnboundedSender<Message>,
    attached: &mut HashMap<SessionId, (u64, JoinHandle<()>)>,
    shutdown: &Notify,
) -> Result<()> {
    match msg {
        ClientMsg::Hello { .. } => bail!("already authenticated"),
        ClientMsg::Spawn { program, cwd, cols, rows } => {
            let spec = programs::spawn_spec(program, cwd, cols, rows).map_err(|e| anyhow!(e))?;
            let session = manager.spawn(program, spec)?;
            out.send(text(&ServerMsg::Spawned { session }))?;
        }
        ClientMsg::List => out.send(text(&ServerMsg::Sessions { sessions: manager.list() }))?,
        ClientMsg::Attach { session_id } => {
            if attached.contains_key(&session_id) {
                bail!("already attached to session {session_id}");
            }
            let a = manager.attach(session_id)?;
            out.send(text(&ServerMsg::Attached { session: a.info.clone() }))?;
            if !a.snapshot.is_empty() {
                out.send(Message::Binary(encode_output(session_id, &a.snapshot).into()))?;
            }
            if !a.info.alive {
                out.send(text(&ServerMsg::Exited { session_id, exit_code: a.info.exit_code }))?;
            }
            let fwd = out.clone();
            let mut events = a.events;
            let task = tokio::spawn(async move {
                while let Some(first) = events.recv().await {
                    // Drain whatever is *already* queued. Under load this merges many small chunks
                    // (spinner redraws, log lines) into one frame; when idle nothing is queued, so a
                    // keystroke echo goes out immediately with zero added latency.
                    let mut batch = vec![first];
                    while batch.len() < 4096 {
                        match events.try_recv() {
                            Ok(ev) => batch.push(ev),
                            Err(_) => break,
                        }
                    }
                    for item in coalesce(batch, MAX_FRAME_BYTES) {
                        let m = match item {
                            Outgoing::Output(id, bytes) => Message::Binary(encode_output(id, &bytes).into()),
                            Outgoing::Exited(id, code) => text(&ServerMsg::Exited { session_id: id, exit_code: code }),
                        };
                        if fwd.send(m).is_err() {
                            return;
                        }
                    }
                }
            });
            attached.insert(session_id, (a.subscriber, task));
        }
        ClientMsg::Detach { session_id } => {
            if let Some((sub, task)) = attached.remove(&session_id) {
                manager.detach(session_id, sub);
                task.abort();
            }
        }
        ClientMsg::Input { session_id, data } => manager.write(session_id, data.as_bytes())?,
        ClientMsg::Resize { session_id, cols, rows } => manager.resize(session_id, cols, rows)?,
        ClientMsg::Kill { session_id } => manager.kill(session_id)?,
        ClientMsg::Shutdown => shutdown.notify_one(),
    }
    Ok(())
}

/// Upper bound for one merged output frame (keeps a single frame from monopolising the socket).
pub const MAX_FRAME_BYTES: usize = 256 * 1024;

#[derive(Debug, PartialEq)]
pub enum Outgoing {
    Output(SessionId, Vec<u8>),
    Exited(SessionId, Option<u32>),
}

/// Merges consecutive output events into frames of at most `max_bytes`, preserving byte order
/// and keeping every exit event after the output that preceded it.
pub fn coalesce(events: Vec<Event>, max_bytes: usize) -> Vec<Outgoing> {
    let mut out: Vec<Outgoing> = Vec::new();
    for ev in events {
        match ev {
            Event::Output(id, bytes) => match out.last_mut() {
                Some(Outgoing::Output(last_id, buf)) if *last_id == id && buf.len() + bytes.len() <= max_bytes => {
                    buf.extend_from_slice(&bytes);
                }
                _ => out.push(Outgoing::Output(id, bytes.to_vec())),
            },
            Event::Exited(id, code) => out.push(Outgoing::Exited(id, code)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(id: u32, s: &str) -> Event {
        Event::Output(id, Arc::from(s.as_bytes()))
    }

    #[test]
    fn merges_consecutive_output_and_keeps_exit_after_it() {
        let got = coalesce(vec![o(1, "ab"), o(1, "c"), Event::Exited(1, Some(0)), o(1, "z")], 1024);
        assert_eq!(
            got,
            vec![
                Outgoing::Output(1, b"abc".to_vec()),
                Outgoing::Exited(1, Some(0)),
                Outgoing::Output(1, b"z".to_vec()),
            ]
        );
    }

    #[test]
    fn respects_the_frame_size_limit_at_the_boundary() {
        assert_eq!(coalesce(vec![o(1, "abc"), o(1, "de")], 5), vec![Outgoing::Output(1, b"abcde".to_vec())]);
        assert_eq!(
            coalesce(vec![o(1, "abc"), o(1, "de")], 4),
            vec![Outgoing::Output(1, b"abc".to_vec()), Outgoing::Output(1, b"de".to_vec())]
        );
    }

    #[test]
    fn never_merges_across_sessions() {
        assert_eq!(
            coalesce(vec![o(1, "a"), o(2, "b")], 1024),
            vec![Outgoing::Output(1, b"a".to_vec()), Outgoing::Output(2, b"b".to_vec())]
        );
    }
}
```

**Step 5:** PASS (4 e2e + 3 unit tests), and re-run the whole crate: `cargo test -p kaava-supervisor`.

**Step 6:** commit `feat(supervisor): token-authenticated WebSocket server`.

**Review fixes (2026-11-22, `fix(supervisor): …` after Task 8).** The code above is the original sketch; `server.rs` / `session.rs` as built differ as follows, and Tasks 9–12 rely on it:
- `serve(listener, token, manager, shutdown)` is unchanged; `serve_with(…, ServerConfig)` adds the tunables (hello timeout, output cap and resync mark, unauthenticated-connection cap) and a test hook that exposes each connection's output `Backlog`.
- **Bounded output per connection** (who is overrun, and when, changed after Task 12: see the last "As built" of this task). Queued output bytes (live output + replays) are counted until written. Live output may not take a connection past `MAX_QUEUED_OUTPUT` (8 MiB, twice the 4 MiB scrollback). A session whose next chunk would is *overrun* there: its live stream to that connection stops and its still-queued output for it is dropped. Once less than `RESYNC_BELOW` (1 MiB) is queued, the server re-attaches it exactly like a client `attach` (atomic snapshot + subscription): `Attached`, replay, `Exited` if dead, then live. One overrun session is resynced at a time. The PTY reader never waits, and other connections are untouched. **So a client can receive an unsolicited `Attached` for a session it is already attached to, at any time** (Tasks 10/11).
- A re-attach supersedes whatever the previous attachment of that session still had queued on the connection (its `Attached`, replay, `Exited`). Re-attaching after `Exited` always succeeds. `already attached` is only returned while the session is alive.
- Shutdown: `serve` refuses new spawns ("supervisor is stopping"), waits up to 3 s (`SPAWN_DRAIN`) for spawns under way, then `kill_all`. `SessionManager::kill_all` refuses later spawns too, and waits (up to 2 s) for a session that is still starting, then ends it with the rest. Worst case about 3 + 2 + 3 (close grace) + 1 (terminate) = 9 s.
- Sessions still starting are neither listed nor attachable (they may still fail to start).
- WebSocket hardening: browser `Origin` must be the Kaava webview (`http://tauri.localhost`, `https://tauri.localhost`, `tauri://localhost`, or the dev server `http://localhost:1420`; no `Origin` is fine) or the handshake gets 403; messages and frames are capped at 32 MiB (`MAX_MESSAGE_BYTES`; a paste is one `input`); at most 16 connections may be waiting to authenticate; accept errors back off 50 ms; the token is compared in constant time.

**As built: output batching, fair overrun, focus (2026-11-22, `perf(supervisor): …` after Task 12).** Task 12 measured the output path above failing three ways (its numbers table): a flood reached the client as ~44 000 messages/s of ~77 bytes and cost the supervisor a full core; a client spending ≥ 20–30 µs per message fell hundreds of milliseconds behind; and a client slower than the flood in bytes waited seconds for its echo while the cap reset innocent sessions. The output path is now:
- **Adaptive coalescing per session, before the broadcast** (`session.rs`, `Coalescer`). A chunk that arrives within `COALESCE_WINDOW` (1 ms) of the session's previous chunk is held, with what follows it, until 1 ms after the first held chunk or until `COALESCE_MAX` (64 KiB) is held, whichever comes first. The **first chunk after a quiet period goes out at once, before the reader's callback returns, with no timer** (a keystroke echo in a quiet tab is never held). Held batches are sent by one `pty-coalesce` thread per manager that sleeps with `std::thread::sleep` (a high-resolution waitable timer on Windows; tokio timers and condvar timeouts wait for the 15.6 ms system tick), or by the reader itself at the size cap. Exit sends what is held before `Exited`; an attach's snapshot never contains held output, which reaches the new subscriber live. Why here and not in each connection's writer: the per-chunk work (the `sessions` lock, the scrollback push, the allocation, a send per subscriber, the backlog accounting) is paid once per batch for every subscriber, and the session's own arrival rhythm decides what is back to back. Bytes are copied once from the read buffer into the batch, which is built as a ready output frame (`Chunk`: session id, then the bytes, in a `bytes::Bytes`); a batch the writer sends unmerged goes to the socket as that frame with no further copy. A held batch starts with room for 8 KiB (`HELD_START`, so a flood's batches seldom reallocate); `Bytes::from(Vec)` keeps the whole allocation for as long as the batch is queued, so a batch that fills less than half of it is moved into one of its own size when it is sent (review fix: before, each ~200 B status redraw held 8 KiB, ~40× what a connection counts for it, so a stalled client's 8 MiB cap was ~300 MB of memory). That copy only happens for batches under 4 KiB (a `Vec` grown past its start is always at least half full); a lone chunk after quiet is allocated at its size and is never copied. The arrival time a chunk is coalesced by is read under the `sessions` lock that every timer is armed under, so deadlines are armed in the order of their instants (the timer thread sleeps until the earliest it has seen). The reader never waits for the timer or any client.
- **The per-connection queue is the backlog** (`backlog.rs`). Sessions write their output straight into per-attachment *lanes* of the connection's `Backlog` (no forwarder task or channel in between); the writer takes batches of up to `WRITE_BATCH` (64 KiB) of output, merging consecutive output of one lane into frames of up to `MAX_FRAME_BYTES` (64 KiB, was 256 KiB). Order within a lane is kept (`Attached`, replay, live output, `Exited`). Across lanes, the **primary session's output goes first**: the session the client named with `focus`, else the one it last sent input to; everything else, control messages included, goes in the order it was queued, and the primary's output never goes ahead of a control message queued before it (review fix: a `Spawned`, `Sessions` or `Error` used to wait for as long as the primary had output queued, which a busy visible tab always has; now it waits at most for the primary's output queued before it, and goes ahead of other lanes' older output rather than making the primary wait for it; with no primary output waiting, everything goes in queue order, so a client can still use a reply as a marker after the output of what it asked for earlier). Nothing a client does depends on the order of two sessions' output.
- **Fair overrun.** Every queued byte (live output and replays) is counted from when it is queued until it is written, and **live output** may not take the live part of that count past `MAX_QUEUED_OUTPUT` (8 MiB). Replays are not held to the cap (review fix): each is what the client asked for, or a resync, at most one scrollback per attachment, and dropping one only means sending it again. Live output that would pass the cap first overruns the lanes *responsible*: each time the lane holding the largest share of the queued **live** output, where the focus's and the input session's shares count `PROTECTED_WEIGHT` (8) times less; if dropping all the live output still queued would not make room (a chunk bigger than the cap, or the rest is being written), the arriving lane goes. An overrun lane's queued output is dropped at once, so the memory is freed even while the socket is blocked (before, the bytes stayed in the writer's channel until it got to them). Memory toward one client is therefore at most the cap plus the replays queued: the ones it asked for, and at most one resync at a time (a resync waits until less than `RESYNC_BELOW` is queued, replays included). **Time bound:** live output of a session *other than the primary* that has waited more than `MAX_QUEUE_AGE` (500 ms) also overruns the lane holding the most live output, other than the primary's, if that is at least `AGE_OVERRUN_MIN` (64 KiB): the cap bounds memory, the age bounds how far behind a client falls on what it does not show (at 2 MiB/s the 8 MiB cap alone is 4 s). A lane's age is that of its oldest live output, not of its `Attached` or replay. The backlog reports each overrun lane to its connection on a channel.
  - **Why the primary is spared the age bound** (review fix). Behind a 2 MiB/s client, a visible tab that is resynced (the user switched to an overrun tab, or it was overrun once) has its 4 MiB replay take ~2 s to write; if it keeps writing ≥ 32 KiB/s meanwhile, its lane reaches 64 KiB with output older than 500 ms, it was overrun again, resynced again once the replay drained, and so on every ~2 s: the tab never streamed. Of the three fixes considered, exempting the primary is the robust one. Suspending the age bound while a lane's replay is in flight leaves the same trap one step later: the output queued behind the replay is already seconds old when the replay completes. Measuring age from the lane's last completed write would also stop the bound from ever firing on a hidden flood the writer is draining at the client's rate, which is what it is for (that flood fills the socket ahead of the visible echo). Exempting the primary needs no timing state: it is sent first, so its own backlog holds up only itself, and overrunning it can only swap that backlog for a whole scrollback (usually more). It stays bounded by the cap (protected, `PROTECTED_WEIGHT`), and a hidden flood behind a slow client is still overrun for age, the primary's replay in flight or not.
  - **Why replays do not choose the victim** (review fix). When the UI restored 3 or more full tabs at once, a quiet hidden tab's fresh 4 MiB replay was the biggest share, so live output from any tab overran it, and it was sent again. Choosing by live output and capping live output alone, every restored tab gets exactly one `Attached` and one replay.
- **Socket send buffer** `SEND_BUFFER` = 64 KiB (`SO_SNDBUF`, via `socket2`): Windows grows it for a slow reader, and whatever the kernel holds is sent before anything the backlog would put first. What sits in the *client's* receive buffer cannot be bounded from here (see Task 12's numbers: the one transient left).
- **Resync policy.** Below `RESYNC_BELOW` (1 MiB), overrun sessions are re-attached one at a time as before, the primary one first. If the client has sent `focus`, a *hidden* overrun session is resynced only once it has quietened (no more than `RESYNC_QUIET_BYTES`, 64 KiB, written between two `RESYNC_CHECK`s, 250 ms apart) or once it is focused (judged only over a whole check period: right after an overrun even a flood has written almost nothing): each resync sends the whole scrollback (up to 4 MiB) ahead of the visible session's output, and a flood would only be overrun again. A client that never sends `focus` keeps the old behaviour (every overrun session resynced once the queue drains).
- **Protocol (additive, optional).** New client message `focus {session_id}`: no reply; sent by the UI on every tab switch (`activate`) and after every `welcome`'s restore. `welcome` gains `features: ["focus"]` (`FEATURE_FOCUS`); a client sends `focus` only if it is listed, and an older supervisor's `welcome` has no `features` (parsed as empty on both sides), so a new UI never sends it an unknown message, and an old UI simply never sends it. Shared fixtures: `client_msgs.json` (`focus`), `server_msgs.json` (`welcome` with features, `welcome_no_features`).
- `ServerConfig` gains `max_queue_age` and `resync_check_every` (how often overrun hidden sessions are looked at, `RESYNC_CHECK` by default; each is still judged over at least a whole `RESYNC_CHECK`: lets a test look every 10 ms, so a rule that judged early would show). `Backlog::release` takes the batch's `Taken` (bytes, and how many of them are replay). `SessionManager::attach_bounded(id, &backlog)` now returns the `Lane` (the backlog holds the replay and the stream); `attach` (a channel, for tests and tools) is unchanged. `Event::Output` carries a `Chunk` (derefs to the bytes).
- Tests: the coalescer's decisions are a pure state machine driven with explicit instants (deterministic, no clock: a lone chunk after quiet is sent with no timer armed; back-to-back chunks merge until the window and the size cap, a late chunk joins the due batch; interleaved sessions merge separately), plus the real timer thread; the backlog's overrun picks the biggest producer, protects focus and input, frees an overrun lane's bytes at once, applies the age bound only to real shares, and puts the primary session first; `a_hidden_flood_is_resynced_once_shown_not_while_it_floods` (e2e) checks the resync policy against a real flood. Review fixes added (each written first and seen failing, then mutation-checked): `the_visible_session_is_never_overrun_for_age_while_its_replay_is_written` (the reviewer's scenario: focus or input, a 4 MiB replay in flight, 1 KiB every 10 ms; overrun at 640 ms before), `a_hidden_flood_is_still_overrun_for_age_while_the_visible_replay_is_written` (overrun at 500–520 ms), `the_age_bound_neither_counts_nor_overruns_the_primary_session`, `a_lanes_age_is_its_live_outputs_not_its_replays`, `the_age_bound_picks_the_lane_with_the_most_live_output_not_the_biggest_replay`, `restoring_full_tabs_to_a_slow_client_overruns_no_replay` (4 × 4 MiB replays to a simulated 2 MiB/s writer over 12 s: no overrun, one `Attached` and one replay each), `a_control_message_is_not_held_behind_a_busy_primary_session`, `a_held_batch_holds_about_as_much_memory_as_it_counts` (1000 redraws through the real path: 8.26 MB allocated for 210 KB counted before, now ≤ 2× + headers), `the_arrival_time_is_read_under_the_sessions_lock`; e2e `a_busy_tab_shown_after_an_overrun_streams_after_one_replay_behind_a_slow_client` (a 512 KiB/s session, a 1 MiB/s client: exactly one resync, then > 1 MiB live in 6 s) and `a_hidden_session_is_judged_quiet_only_over_a_whole_check_window` (a burst, 100 ms of silence, then 128 KiB every 100 ms, looked at every 10 ms: never resynced while hidden). `kaava-test-flood` gained `--kibps` and a burst/pause/pulse mode for them. `a_stalled_client_is_bounded_…` now allows the cap plus one scrollback (a resync's replay on top of the capped live output). The UI's `focus` wiring is tested in `main.test.ts` (main.ts itself in jsdom, with a fake WebSocket): sent after every restore (a reconnect included), on every tab switch and for a spawned tab, never to a supervisor that does not list the feature. The echo benchmark gates the idle case too (p95 ≤ 1 ms, p99 ≤ 5 ms: an echo held for the 1 ms window fails it).

**As built: kitty flags on the wire (2026-11-23).** Backward-compatible, like `focus`:
- `welcome.features` lists `"kitty"` (`FEATURE_KITTY`) besides `"focus"`: the supervisor tracks kitty flags. A client must neither answer `CSI ? u` nor send kitty-encoded keys to a supervisor that does not list it.
- `attached` gains `kitty_flags` (u8): the flags as of the end of the replay that follows it. Always sent; `#[serde(default)]` (and optional in `protocol.ts`), so an older supervisor's `attached` reads as 0, and an older client ignores the field.
- New `kitty {session_id, flags}`: the flags changed. Queued in the session's lane, so it reaches the client in order with the output, right after the frame whose last bytes changed them; never sent for a session the connection is not attached to. An older client drops it as a malformed message (it logs a warning and carries on).
- **No test binds outside loopback** (`test(supervisor): no firewall prompts …`): `serving_on_a_non_loopback_address_is_refused` bound `0.0.0.0`, and Windows Defender Firewall asked about every rebuilt test binary. Now `check_loopback` is unit-tested on literal addresses, and the test-only `ServerConfig::checked_addr` hands `serve` a non-loopback address to check while the listener stays on 127.0.0.1 (removing the check from `serve_with` fails that test).
- The shared fixtures (`server_msgs.json`: `welcome` with both features, `attached` with `kitty_flags` 0, `attached_kitty` with 5, `kitty`, `kitty_off`), the contract tests in both languages (`contract.rs`, `server_contract.rs`, `protocol.test.ts`, which also checks the u8 range and an `attached` without the field) and `protocol.ts` (rules list included) cover them.

**As built: hidden tabs are paused (2026-11-23, the ★17 fix).** Measured on the user's PC (Task 13 ★17): with 9 hidden busy tabs, one flooding at 3.7 MiB/s, Kaava's overhead was 60 % of a core against Windows Terminal's 26 %, and 36 points of it were the WebView2 renderer parsing the hidden flood in xterm.js. Now the UI neither receives nor parses a hidden tab's output; the tab is caught up when shown.
- **Protocol (additive; `welcome.features` lists `"pause"`, `FEATURE_PAUSE`).** Client `pause {session_id}`: stop this connection's live output of the session (attaching it first, without `attached` or a replay, if it is not attached). Client `resume {session_id}`: stream it again, caught up atomically (attaches a session not attached; does nothing for one that streams). Server `activity {session_id}`: a paused session wrote output (once per pause, at its first output after it). `attached` gains `catch_up` (sent only when true): do not reset, write the frame that follows as is. Neither client message gets any other reply; an older supervisor never gets them (the client checks the feature), and an older client never sends them, so nothing changes for it. Explicit per-session messages rather than "only the focused session streams": several panes may show sessions at once later (a split view), and `focus` keeps its meaning (send order and overrun protection).
- **Generic catch-up.** The client follows `attached` alone: plain, it resets and applies the frame after it; with `catch_up`, it applies the frame without a reset. What the frame holds is the supervisor's choice: today, with `catch_up`, the output written since the client last received any of the session's, when the scrollback still holds all of it; without, the whole scrollback. The headless VT (next task) can send a screen snapshot instead with no protocol change.
- **Pausing** (`SessionManager::pause`, one `sessions` lock): the live lane is closed (what it held unwritten is dropped) and a *paused attachment* (`Subscriber::Watch`) takes its place, so every byte goes either to the lane or after the pause. The watch sends `activity` at the first output and `exited` at the end (at once, for a session that has already ended). Output already taken by the writer still reaches the client, which writes it and answers its queries as usual (the client never drops frames of a paused tab).
- **Where the client is: stream offsets.** Every delivered chunk carries its stream offset (`Chunk::end`: all bytes the session delivered up to and including it). Each lane records the offset of the last output the *writer took* from it (`Queue::position`; `None` until its replay is taken, since the client may not have reset yet; a catch-up lane starts at its `from`). `Backlog::close` returns it, so a pause knows exactly how far the client's terminal is (taken output is on the socket or in flight, and will be parsed).
- **Resuming** (`SessionManager::resume`, one lock, like an attach): the watch is removed and a lane opened. Caught up (`attached` with `catch_up`, frame = scrollback from that offset on) if the offset is known, the session is alive and the scrollback still starts at or before it; else a plain `attached` and the whole replay (a tab restored hidden, a pause before its replay was written, a tab hidden until the ring wrapped past it, or an ended session, whose stale screen shows the exit). Then live output. No byte is lost or repeated: `pausing_and_resuming_a_streaming_tab_loses_and_repeats_nothing` (25 random pauses and resumes of a streaming session; the rebuilt terminal stream equals a never-paused recorder's byte for byte; every resume a catch-up) and `a_tab_resumed_after_its_scrollback_wrapped_is_replayed_whole`.
- **Queries: exactly one reply, across the pause.** A paused attachment is no live client (`Subscriber::is_live`): queries in output only paused (or overrun) attachments see are answered by the supervisor at delivery, as for a detached session. Output dropped unwritten (by a pause, a detach, an overrun, or a dropped connection) carries its replies (`Chunk::replies`, computed at delivery with the kitty flags of its point in the stream); the lane collects them (`Lane::unanswered`) and the session sends them to the program, once, when it next finds the lane stale or when the lane is detached (the connection detaches an overrun lane at once), before the reply to anything later. Straddles, tested in `session.rs`: written before the pause → the client answers; queued at the pause → the supervisor, once; held by the coalescer or written after the pause → the supervisor; in a catch-up → nobody (answered already); after the resume → the client. This also settles the review's finding that queries inside an overrun lane's dropped items went unanswered: they are answered now. Still unanswered: output on the socket when the connection drops (in flight).
- **Kitty flags and win32-input-mode across a pause.** A catch-up keeps the client's terminal, so its win32 state (parsed from `?9001h/l`) is intact and the catch-up carries any change; `attached.kitty_flags` is the flags as of the end of the frame, applied after it is parsed, exactly as for a replay. A full replay is as before.
- **Mode state (the accepted limitation).** Tabs are now caught up far more often than they were replayed, but a catch-up is no replay: the terminal and its modes are kept. Full replays are as frequent as before plus the first show of a tab restored hidden and a tab hidden until its ring wrapped. For a Claude tab whose 4 MiB ring has wrapped (about an hour of an active session), such a full replay loses bracketed paste, the hidden cursor and focus reports, as a reattach did before. A minimal mode snapshot in the supervisor (the modes' last values replayed ahead of the scrollback) was built and tested, then dropped at the user's decision in favour of the headless VT (next task), which keeps the whole screen and modes.
- **Review fixes in the same change.** `welcome` lists `kitty` only when the sessions run under the bundled OpenConsole (`server::features`: under the inbox conhost the protocol never reaches the terminal). Any `CSI ? … u` is the kitty query, whatever its parameters, as in WT (`VTID("?u")`), in the supervisor (`vt.rs`) and the client (`session.ts`). `CSI = flags ; mode u` with a mode WT has no case for still makes the stack entry WT makes, and the mode is taken modulo 256 as WT's `uint8_t` enum cast does (257 is Replace).
- **Mutation-checked** (on the final tree): 25 deliberate breaks of the supervisor side each fail a test (position not advanced by taken output, or taken at the queued end; replay not setting the position; dropped output owing nothing; answering what a client received; the split path answering itself; a paused attachment counted as live; activity on every output; no exit for a paused tab; never catching up; catching up past the scrollback (unit and e2e) or for an ended session; stale lanes' owed replies not answered at broadcast, at pause or at detach; `append_from` losing the ring's second half; any `CSI ? N u` not a query; no entry for an unknown set mode; the mode not truncated to a byte; kitty always offered; pause never offered; the server forgetting the position, or not resuming); 17 in the frontend (main.ts's real wiring in `main.test.ts`: the kitty query handler registered after the reply guard, hidden tabs attached instead of paused on restore or the shown one paused, a switch not pausing the tab left or not resuming the tab shown, pausing an older supervisor, the activity mark on the shown tab or kept once shown, `catch_up` ignored, the switch not timed; `session.ts`: a catch-up that resets, a paused tab's exit dropped, a paused tab no longer answering in-flight queries, `CSI ? N u` not answered, a detach keeping the pause; `protocol.ts`: `catch_up` or `activity` not validated).

**As built: hidden tabs stream while light, held only while heavy (2026-11-23, review of the pause).** Supersedes the previous "As built" where they differ. The review found that a paused tab got the supervisor's limited answers to its queries: CPR, OSC 10/11, DA2, XTVERSION and DECRQSS unanswered, DECRQM "not recognized". The common trigger: start claude, nvim, fish or a WSL program and switch away during its first second or two. The lead's decision: a hidden tab is paused only while it produces heavy output; otherwise it streams, and xterm.js answers its queries live.
- **Policy** (`session.rs`, `HiddenPolicy`, decided by the supervisor per session, at each delivered chunk; `pause` now means "this tab is hidden"). A token bucket over the session's delivered output: `HIDDEN_RATE` 128 KiB/s with bursts of `HIDDEN_BURST` 64 KiB (half a second at the rate). A chunk that does not fit makes the session *heavy* for `HIDDEN_HOLD_OFF` 1 s after. A heavy session's hidden attachments are *held*, exactly as a pause was (lane closed at the client's position, `activity` once, `exited`, the supervisor answers). At the first chunk once it is light again, each held attachment streams again on its own, caught up atomically (`attached` with `catch_up`, then the chunk live). A new session streams to hidden tabs for its first `STARTUP_GRACE` 2 s whatever it writes. Why these values: a hidden xterm.js parses 1 MiB in 15-25 ms (`replay.bench.test.ts`), so 128 KiB/s costs the UI at most about 0.3 % of a core per tab, against the 3.7 MiB/s flood that made pausing worth it (30× more). `kaava-loadgen claude-like` writes about 1 KiB/s (10 146 bytes in 10 s), and a real Claude session's busiest redraws are tens of KiB in bursts, well inside the bucket. The hold-off keeps a flood that pauses between bursts from being caught up and held again every time, and the grace covers a program's startup burst and queries.
- **Mechanics.** A hidden attachment (`session::Hidden`, shared by the session's subscribers and the connection's `Slot::Hidden`) streams in a lane or is held. `Session::send` meters the chunk and switches hidden attachments (`steer_hidden`) *before* recording it, under the `sessions` lock. To hold: `backlog.close`, `Lane::position` (the lane keeps where the writer left it when it is removed, overrun included), owed replies answered. To stream: `open_lane` from that position, a catch-up (or the whole replay if the position is unknown or wrapped), then the chunk goes live. `pause` keeps the live lane (holding at once if the session is heavy now). A tab restored hidden is replayed at its session's next light output. A hidden lane that is overrun is held from where the writer left it: in the broadcast, or by the connection's report (`lane_dropped`). It is not resynced. `resume` is always answered by `attached` and a frame. A tab that streamed while hidden gets `catch_up` and an empty frame in its own lane, after what is queued (`Backlog::caught_up`). A held one gets the catch-up or the replay, as before. Pausing an ended session that is attached changes nothing: its lane delivers the exit once (`Ok(None)`). The kitty flags of a catch-up opened mid-chunk are those as of its end (`Session::flags`), not of the chunk being split.
- **Hidden lanes linger** (`backlog.rs`, `HIDDEN_LINGER` 250 ms, `ServerConfig::hidden_linger`). A lane streaming a hidden tab (`Lane::set_lingers`) holds its output up to 250 ms, merged. A claude-like tab's 12 redraws a second become 4 messages. Output goes at once, with everything before it, when it carries a query the supervisor recognizes (DA1, which apps send last as a sentinel after their other startup queries; kitty's; DECRQM), a control message, or a catch-up. The primary session never lingers, and nothing lingers once the connection is finishing. The writer wakes when the first lingering output is due.
- **Found while measuring: xterm.js 6.0.0 rendered hidden terminals** (fixed by `apps/desktop/patches/@xterm__xterm@6.0.0.patch`, applied by pnpm through `patchedDependencies`). The first build of this policy cost the renderer 6-6.6 % of a core for 7 hidden claude-like tabs, and lingering alone barely helped (4.5-5.1 %). A V8 profile over CDP showed `WidthCache._measure` on top, and a MutationObserver showed each hidden pane re-measuring about 5 000 glyphs a second. The cause is in xterm.js. Every scroll refreshes the selection, and `RenderService.handleSelectionChanged` then renders every row, ignoring the pause the IntersectionObserver set. In a `display: none` pane, the DOM renderer measures every glyph's width as 0, which its width cache never keeps, so every new line forced a layout per cell. The patch makes that path respect the pause (it owes the selection redraw and a full refresh, as the other paths do). It patches `lib/xterm.mjs`, the bundle Vite ships, and the TypeScript source for reading; Vitest is aliased to the same bundle (`vite.config.ts`), so the tests run the code that ships. `hidden-render.test.ts` checks that a hidden terminal touches no row while 30 lines scroll it, and shows the last line once visible. Unpatched, it fails with 80 row mutations. The bug predates this change: it also cost every streaming hidden tab before tabs were paused. Upstream it is xterm.js #6208 (open; same cause and fix), with PR #6283 open. Drop the patch once a release has the fix. **Hiding panes another way is no substitute** (measured without the patch, same load, renderer % of a core; the patch: 1.5-4.3, mean 2.4 over 5 runs). `visibility: hidden` in place never pauses: 8.1. Moving them out of the viewport pauses and stops the glyph measuring, but each scroll still rebuilds every row, now with real layout: 6.6. `content-visibility: hidden` also pauses and measures normally, and still rebuilds every row (92 a second per pane, against 0 patched): 3.5-4.2.
- **Queries.** A light hidden tab's queries are answered by its terminal, live. A heavy (held) tab's are answered by the supervisor's limited policy until the headless VT exists (documented, accepted): DA1, kitty's flags and DECRQM ("not recognized"), and nothing for CPR, OSC 10/11, DA2, XTVERSION and DECRQSS. **Order of replies:** the supervisor keeps the order of its own replies, and each client keeps the order of its own. Across a hold, a client's reply to a query it was written before the hold can reach the program after the supervisor's reply to a later query (the client parses at its own pace). Keeping that order would need the client to acknowledge what it has parsed, which is not cheap. Holds now happen only at heavy transitions, so this is much rarer than it was with every pause.
- **Client** (`session.ts`, `main.ts`). Only `pause()` and `stream()` say what the connection asked for. A late `attached` used to set the view to streaming: the reply to a `resume` sent before a later pause, a resync queued before the pause, or the supervisor catching a hidden tab up by itself. The next show then sent no `resume`, and the tab sat frozen (the reviewer's race test). `exited` is shown once per reset. A tab whose session has ended is not paused when left. A switch, or a pause, disarms the previous switch's wait for its catch-up, so a later resync is not measured as a switch. `protocol.ts` states the new rules.
- **Tests** (each written first and seen failing, or mutation-checked; independent literal expected values). Supervisor: a hidden quiet session's CPR, OSC 11, DECRQM, DA1 and kitty queries all reach its client live, and the supervisor answers none. A flood is held at exactly the chunk that empties the bucket (the 5th of 16 KiB every 2 ms), and its 16 later queries are answered once each. The return after the hold-off is byte-exact (not before it), and the chunk that brings it back is live. One reply per query on every side of a transition: written before, queued at the hold, in the chunk that holds, while held, in the catch-up, in the chunk that brings it back. The startup grace. An overrun while streaming, and by another session (the report). Showing a tab that streamed while hidden. Restored hidden. A catch-up's kitty flags. Detaching a hidden tab. Lingering: merged and due at 250 ms, sent at once for a query, a message, a catch-up, the end and the primary, and the writer woken on time. Review items: a frame merged from two chunks moves the position to the *second* chunk's end (`run.last()` → `run.first()` is now killed), and queries in output a dropped connection never wrote are answered once (`abandon` without `owe` is now killed). e2e (`server_e2e.rs`; seeds printed, `KAAVA_TEST_SEED` replays one): 25 seeded pause/resume rounds behind a reader slower than the 1 MiB/s stream are byte-exact, with frames merged (`Backlog::merged_frames`). The same rounds with the recorder held too (DA1 every 7th flood line) check that each query gets exactly one reply: queries in the stream = those whose last byte reached the tab live + those the supervisor answered (`SessionManager::answered_bytes`). A hidden tab is held through a 4 MiB burst (under 1 MiB reached it) and caught up by itself 1.5 s after it. A quiet hidden tab streams; one restored hidden is replayed at the next output. Held tabs, as before (`HiddenPolicy::ALWAYS_HOLD`), including a second `pause` changing nothing. Frontend: the reviewer's race, a resync after a pause, a catch-up after a later pause, activity in flight, a switch while the connection is down or before the restore, ended tabs, switch timing.
- **Mutation-checked** on the final tree: 39 breaks of the supervisor each fail a test. The policy (never hold, never stream again, no grace, no hold-off, no refill, no burst, steering after recording, held counted live, streaming counted not live, the position forgotten, resume always reopening, an overrun lane not held, pause never holding at once, an ended lane hidden, catch-up flags running ahead, the report not holding, activity on every output, a held exit untold, `detach_hidden` not answering / not unsubscribing / not closing, the position not kept at removal, the shown marker ending at 0, delivered flags not tracked, `answered` not counted, the shown flags wrong). Lingering (never, queries lingering, while finishing, the primary, the writer not woken, an empty batch, a hidden lane never set lingering, a shown one still lingering, a reopened one not). `run.last()`, `abandon`'s `owe`, and the connection's `resume` / second `pause`. 9 in the frontend: `onAttached` setting streaming, the exit shown twice or not again after a reset, a pause or a switch keeping the timer, ended tabs paused or not resumed, stray `TAURI_ENV_*`, and the xterm.js patch. One branch had no caller and was removed (`unsubscribe` of a hidden attachment). Not tested: `steer_hidden` not reopening a lane for a finished connection, which only saves a copy until the connection detaches.
- **Measured** (Task 12's last "As built"): Kaava overhead 18.0 / 20.0 / 18.7 % of a core, against 17.0 / 16.8 % for the build that paused every hidden tab (WT 25.9 %). The renderer is 1.5 / 2.7 / 1.5 % against 1.2 / 1.3 %, so 7 streaming hidden claude-like tabs cost it 0.3-1.5 points.

---

### Task 9: Supervisor binary (`run` / `stop`) + real-process test

**Files:**
- Create: `crates/kaava-supervisor/src/main.rs`
- Test: `crates/kaava-supervisor/tests/supervisor_process.rs`

**Step 1: Failing test**

```rust
mod common;

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use common::Client;
use kaava_ipc::{ClientMsg, Program, ServerMsg, endpoint, launcher::ensure_supervisor};

const EXE: &str = env!("CARGO_BIN_EXE_kaava-supervisor");

fn stop(state: &Path) -> std::process::ExitStatus {
    Command::new(EXE).arg("stop").env("KAAVA_STATE_DIR", state).status().unwrap()
}

/// Never leave an orphaned supervisor behind, even when an assertion fails.
struct StopOnDrop(PathBuf);
impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = stop(&self.0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn detached_supervisor_keeps_sessions_across_clients_and_stops_on_request() {
    let state = tempfile::tempdir().unwrap();
    let _guard = StopOnDrop(state.path().to_path_buf());

    let ep = ensure_supervisor(state.path(), Path::new(EXE), Duration::from_secs(15)).expect("supervisor starts");
    let again = ensure_supervisor(state.path(), Path::new(EXE), Duration::from_secs(15)).unwrap();
    assert_eq!(again, ep, "second ensure must reuse the running supervisor");

    let mut a = Client::connect(ep.port, &ep.token).await;
    a.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 100, rows: 30 }).await;
    let ServerMsg::Spawned { session } = a.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    let id = session.session_id;
    a.send(&ClientMsg::Attach { session_id: id }).await;
    a.send(&ClientMsg::Input { session_id: id, data: "Write-Output ('kaava-' + 'proc')\r".into() }).await;
    a.output_until(id, "kaava-proc").await;
    a.close().await;

    let mut b = Client::connect(ep.port, &ep.token).await;
    b.send(&ClientMsg::Attach { session_id: id }).await;
    b.output_until(id, "kaava-proc").await;
    b.close().await;

    assert!(stop(state.path()).success());
    assert!(endpoint::read_live(state.path()).is_none(), "port must be closed after stop");
    assert!(!endpoint::endpoint_path(state.path()).exists(), "endpoint file must be removed after stop");
}

#[test]
fn stop_when_not_running_succeeds_quietly() {
    let state = tempfile::tempdir().unwrap();
    assert!(stop(state.path()).success());
}
```

**Step 2:** `cargo test -p kaava-supervisor --test supervisor_process` → FAIL (no binary target).

**Step 3: Implement `main.rs`**

```rust
use std::{path::Path, sync::Arc, time::Duration};

use anyhow::{Result, bail};
use futures_util::SinkExt;
use kaava_ipc::{ClientMsg, Endpoint, endpoint, paths};
use kaava_supervisor::{server, session::SessionManager};
use tokio::{net::TcpListener, sync::Notify};
use tokio_tungstenite::{connect_async, tungstenite::Message};

const SCROLLBACK_CAP: usize = 4 * 1024 * 1024;

#[tokio::main]
async fn main() -> Result<()> {
    kaava_supervisor::dll_search::harden_dll_search()?;
    let state_dir = paths::state_dir()?;
    std::fs::create_dir_all(&state_dir)?;
    match std::env::args().nth(1).as_deref() {
        None | Some("run") => run(&state_dir).await,
        Some("stop") => stop(&state_dir).await,
        Some(other) => bail!("unknown command {other:?} (expected `run` or `stop`)"),
    }
}

async fn run(state_dir: &Path) -> Result<()> {
    if let Some(ep) = endpoint::read_live(state_dir) {
        eprintln!("kaava-supervisor already running (pid {}, port {})", ep.pid, ep.port);
        return Ok(());
    }
    // Exactly 127.0.0.1:0: `serve` refuses any non-loopback address.
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let token = server::new_token();
    let pid = std::process::id();
    endpoint::write(state_dir, &Endpoint { port, token: token.clone(), pid })?;
    eprintln!("kaava-supervisor {} listening on 127.0.0.1:{port} (pid {pid})", env!("CARGO_PKG_VERSION"));

    let manager = Arc::new(SessionManager::new(SCROLLBACK_CAP));
    let result = server::serve(listener, token.into(), manager, Arc::new(Notify::new())).await;
    endpoint::remove_if_owned(state_dir, pid);
    eprintln!("kaava-supervisor stopped");
    result
}

async fn stop(state_dir: &Path) -> Result<()> {
    let Some(ep) = endpoint::read_live(state_dir) else {
        eprintln!("kaava-supervisor is not running");
        return Ok(());
    };
    let (mut ws, _) = connect_async(format!("ws://127.0.0.1:{}", ep.port)).await?;
    for m in [ClientMsg::Hello { token: ep.token.clone() }, ClientMsg::Shutdown] {
        ws.send(Message::Text(serde_json::to_string(&m)?.into())).await?;
    }
    // The supervisor removes its endpoint file as the last thing before exiting. Stopping can take
    // ~9 s: in-flight spawns (≤ 3 s), a session still starting (≤ 2 s), the close grace (3 s), and
    // terminating stragglers (1 s). So wait 15 s, never less than 10.
    for _ in 0..150 {
        if !endpoint::endpoint_path(state_dir).exists() {
            tokio::time::sleep(Duration::from_millis(300)).await; // let the process finish exiting (releases the exe lock)
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    bail!("supervisor (pid {}) did not stop within 15s", ep.pid)
}
```

`main` must call `dll_search::harden_dll_search()` before anything else (in particular before any session or other DLL load): it limits bare-name DLL loads to the exe's directory and System32, so portable-pty can never pick up a `conpty.dll` from PATH (DLL planting; WezTerm's on this machine). `pty::spawn` also calls it, but `main` should not depend on that.

Note: `serve` is given a fresh `Notify` here, and `ClientMsg::Shutdown` is handled per-connection with the *same* `Notify` passed to `handle_conn` — confirm `serve` threads its own `shutdown` into each connection (it does in Task 8), so a `Shutdown` from any client stops the accept loop.

**As built (review fixes, 2026-11-22).** The `main.rs` above is the original sketch. The real one (`crates/kaava-supervisor/src/main.rs`):
- **`main` is synchronous.** It calls `dll_search::harden_dll_search()` first, before anything can load a DLL by bare name (the tokio runtime included), parses `run`/`stop`, creates the state dir, then builds a multi-thread runtime, `block_on`s the command and shuts the runtime down with a 1 s timeout (a blocking task stuck in a spawn must not keep the process alive).
- **`run`:** installs a console control handler (Ctrl+C / Ctrl+Break ignored; CTRL_CLOSE / LOGOFF / SHUTDOWN trigger the same graceful shutdown as `stop`), then takes the **instance lock** (`instance::InstanceLock`, a named mutex `Local\kaava-supervisor-<FNV-1a of the canonical state dir>`). If another process holds it: exit 0 with "already running" as soon as its endpoint is live, else retry for up to `launcher::LOCK_WAIT` (20 s) and fail. Holding the lock, it binds `127.0.0.1:0`, writes the endpoint (`started` = its own creation time; any file already there is stale and is replaced), and serves. Every 2 s it checks that the endpoint file is still its own and rewrites it (same token, port, pid; atomic, private) if it is missing or replaced. That check runs in a `select!` with `serve`, so it is dropped when `serve` returns, before the file is removed (`remove_if_owned`).
- **`stop`:** reads the file; opens the process by pid **and checks its creation time** (a reused pid is "not running"), holding the handle so the pid cannot be reused while it waits. If the process runs but the port is closed, the supervisor is already shutting down: `stop` says so and waits for the process to exit (≤ 15 s). Otherwise it connects, sends `hello` and requires `welcome`, all within 10 s (a listener that never answers cannot hang it) — on `error`, a close, or anything else it fails ("did not accept the endpoint file's token") and never sends `shutdown` — then sends `shutdown` and waits on the process handle (≤ 15 s) for it to exit. It reports success only once the process has exited, so the exe is unlocked when `stop` returns.
- Tests (`tests/supervisor_process.rs`, `tests/launch_race.rs`): concurrent launches end with exactly one reachable supervisor; a launcher that cannot read the endpoint file once still finds the running supervisor; a deleted or overwritten endpoint file is restored; `stop` refuses a listener that does not welcome the token, and gives up on one that never answers; `stop` treats a reused pid as not running; `stop` waits for a supervisor that is shutting down; Ctrl+C / Ctrl+Break do not stop it; closing its console shuts it down gracefully; session programs are gone when `stop` returns.

**Phase 1 note — instance-lock squatting.** The lock's name in `Local\` is predictable (a hash of the state dir path), and the mutex is created with default security. A Low-integrity process of the same user (a sandboxed browser renderer, say) can create it first and so keep any supervisor from starting (denial of service, not access to sessions). Fix later: create the mutex with an explicit DACL / mandatory integrity label so a lower-integrity process cannot create or open it first, or add a per-user random name component stored next to the endpoint file.

**Step 4:** PASS. Then full suite: `cargo test --workspace` (excluding desktop, not yet a member).

**Step 5:** commit `feat(supervisor): run/stop binary; real detached-process test`.

---

### Task 10: Frontend package, protocol + key handling (Vitest)

**Protocol rules the client must follow** (from the Task 8 server; Task 11's `main.ts` implements them):
- `spawned` replies can arrive in any order (spawns run concurrently); match them by `session.session_id`, never by request order.
- Drop output frames (and `exited`) for sessions the client has no tab for, or has detached from.
- On every `attached`, **reset that session's terminal before writing anything else**: the next output frame for it is the replay of its whole scrollback.
- For a session that has already exited, `exited` follows the replay.
- An `attached` can also arrive **unsolicited**, at any time, for a session the client is already attached to: the server resyncs a client that fell more than 8 MiB or 500 ms behind. Handle it exactly like the reply to a re-attach (reset, then write the replay that follows).
- If `welcome.features` lists `"pause"`, send `pause {session_id}` for every tab that is not shown (after a restore, instead of `attach`) and `resume {session_id}` for the tab being shown, on every tab switch. A hidden tab streams on while its session is light (write its output and answer its queries as usual) and is held while it is heavy: then it gets `activity` once per pause and `exited` when it ends, and no output, apart from frames already on their way. Once light again, the supervisor catches it up by itself with an `attached` (`catch_up: true`) the client did not ask for. `resume` is always answered by `attached` and a frame: with `catch_up: true` do not reset, write the frame as is (for a tab that streamed while hidden, it is empty); otherwise reset as for any `attached`. Only `pause` and `resume` say what the client asked for, never an `attached`. Do not pause a tab whose session has ended (nothing more comes). Show `exited` once per reset. (Added 2026-11-23; see Task 8's "hidden tabs are paused" and "hidden tabs stream while light".)
- If `welcome.features` lists `"focus"`, send `focus {session_id}` for the tab shown, on every tab switch and after every `welcome` (no reply). Its output is sent first and it is overrun last; a hidden tab that keeps flooding after an overrun is resynced once it is shown or quietens. Never send it to a supervisor that does not list it (an older one answers with an `error`). (Added after Task 12; see Task 8's last "As built".)
- The first message must be `hello` with the endpoint token. The reply is `welcome`, or `error` `"unauthorized"` followed by the server closing the socket.
- The replay frame is always sent, even for an empty scrollback (a header-only frame), so the first output frame after every `attached` is the replay.
- `detach` gets no reply. `kill` on a live session ends it, and `exited` follows. `kill` on an exited session removes it, with no reply.
- Other failures are `error` messages with readable text, for example `no session 3`, `already attached to session 3`, `session 3 has exited`, `session 3 is still starting`, `supervisor is stopping`, `bad message: …` and `spawn failed: …`. Only `"unauthorized"` is matched on (`UNAUTHORIZED` in `protocol.ts`).

**Files:**
- Create: `apps/desktop/package.json`, `apps/desktop/tsconfig.json`, `apps/desktop/vite.config.ts`
- Create: `apps/desktop/scripts/prepare-supervisor.mjs`
- Create: `apps/desktop/src/protocol.ts`, `apps/desktop/src/keys.ts`
- Test: `apps/desktop/src/protocol.test.ts`, `apps/desktop/src/keys.test.ts`

`package.json`
```json
{
  "name": "kaava-desktop",
  "private": true,
  "version": "0.0.1",
  "type": "module",
  "scripts": {
    "dev": "node scripts/prepare-supervisor.mjs && vite",
    "build": "node scripts/prepare-supervisor.mjs && tsc --noEmit && vite build",
    "typecheck": "tsc --noEmit",
    "test": "vitest run",
    "tauri": "tauri"
  },
  "dependencies": {
    "@tauri-apps/api": "^2.12.5",
    "@xterm/addon-fit": "^0.11.0",
    "@xterm/addon-unicode11": "^0.9.0",
    "@xterm/addon-webgl": "^0.19.0",
    "@xterm/xterm": "^6.0.0"
  },
  "devDependencies": {
    "@tauri-apps/cli": "^2.12.6",
    "typescript": "^7.0.2",
    "vite": "^8.3.8",
    "vitest": "^5.1.1"
  }
}
```

`tsconfig.json`
```json
{
  "compilerOptions": {
    "target": "ES2022",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "lib": ["ES2022", "DOM", "DOM.Iterable"],
    "types": ["vite/client"],
    "strict": true,
    "noEmit": true,
    "resolveJsonModule": true,
    "skipLibCheck": true
  },
  "include": ["src"]
}
```

`vite.config.ts`
```ts
import { defineConfig } from 'vitest/config';

export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: 'es2022' },
  test: { environment: 'node' },
});
```

`scripts/prepare-supervisor.mjs` — the running supervisor locks its .exe on Windows, so stop it before rebuilding. (Dev restarts therefore end dev sessions; the survival check in Task 12 uses a built exe instead.)
```js
import { execFileSync, spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
const release = process.env.TAURI_ENV_DEBUG === 'false';
const exe = path.join(root, 'target', release ? 'release' : 'debug', 'kaava-supervisor.exe');

if (existsSync(exe)) spawnSync(exe, ['stop'], { stdio: 'inherit' });
execFileSync('cargo', ['build', '-p', 'kaava-supervisor', ...(release ? ['--release'] : [])], { cwd: root, stdio: 'inherit' });
```

**Step 1: Failing tests**

`src/protocol.test.ts`
```ts
import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/client_msgs.json';
import { decodeOutput, msg, type ClientMsg } from './protocol';

const built: Record<string, ClientMsg> = {
  hello: msg.hello('t0k'),
  spawn: msg.spawn('claude', 'C:\\work', 120, 40),
  spawn_no_cwd: msg.spawn('shell', null, 80, 24),
  list: msg.list(),
  attach: msg.attach(3),
  detach: msg.detach(3),
  input: msg.input(3, '\u0003'),
  resize: msg.resize(3, 100, 30),
  kill: msg.kill(3),
  shutdown: msg.shutdown(),
};

describe('client messages', () => {
  it('cover exactly the fixture shared with the Rust supervisor', () => {
    expect(Object.keys(built).sort()).toEqual(fixtures.map((f) => f.name).sort());
  });
  it('serialize to the fixture JSON', () => {
    for (const f of fixtures) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });
});

describe('decodeOutput', () => {
  const buf = (bytes: number[]) => new Uint8Array(bytes).buffer;
  it('reads a little-endian session id followed by the payload', () => {
    const f = decodeOutput(buf([4, 3, 2, 1, 104, 105]));
    expect(f?.sessionId).toBe(0x01020304);
    expect(new TextDecoder().decode(f!.data)).toBe('hi');
  });
  it('treats a header-only frame as empty output', () => {
    const f = decodeOutput(buf([7, 0, 0, 0]));
    expect(f?.sessionId).toBe(7);
    expect(f?.data.byteLength).toBe(0);
  });
  it('rejects frames shorter than the header', () => {
    expect(decodeOutput(buf([1, 0, 0]))).toBeNull();
  });
});
```

`src/keys.test.ts`
```ts
import { describe, expect, it } from 'vitest';
import { clipboardAction, type KeyLike } from './keys';

const key = (k: string, mods: Partial<KeyLike> = {}): KeyLike => ({
  type: 'keydown', key: k, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods,
});

describe('clipboardAction', () => {
  it('passes Ctrl+C through when nothing is selected (the interrupt must reach Claude)', () => {
    expect(clipboardAction(key('c', { ctrlKey: true }), false)).toBe('passthrough');
  });
  it('copies on Ctrl+C when text is selected', () => {
    expect(clipboardAction(key('c', { ctrlKey: true }), true)).toBe('copy');
  });
  it('copies on Ctrl+Shift+C only with a selection', () => {
    expect(clipboardAction(key('C', { ctrlKey: true, shiftKey: true }), true)).toBe('copy');
    expect(clipboardAction(key('C', { ctrlKey: true, shiftKey: true }), false)).toBe('passthrough');
  });
  it('pastes on Ctrl+V and Ctrl+Shift+V', () => {
    expect(clipboardAction(key('v', { ctrlKey: true }), false)).toBe('paste');
    expect(clipboardAction(key('V', { ctrlKey: true, shiftKey: true }), false)).toBe('paste');
  });
  it('never intercepts Ctrl+Alt (AltGr on many layouts)', () => {
    expect(clipboardAction(key('v', { ctrlKey: true, altKey: true }), false)).toBe('passthrough');
    expect(clipboardAction(key('c', { ctrlKey: true, altKey: true }), true)).toBe('passthrough');
  });
  it('ignores key-up events and unmodified letters', () => {
    expect(clipboardAction({ ...key('v', { ctrlKey: true }), type: 'keyup' }, false)).toBe('passthrough');
    expect(clipboardAction(key('v'), true)).toBe('passthrough');
  });
});
```

**Step 2:** `cd apps/desktop; pnpm install; pnpm test` → FAIL (modules missing).

**Step 3: Implement**

`src/protocol.ts`
```ts
// Mirrors crates/kaava-ipc/src/messages.rs. The shared fixture test keeps them in sync.
export type SessionId = number;
export type Program = 'claude' | 'shell';

export interface SessionInfo {
  session_id: SessionId;
  title: string;
  program: Program;
  alive: boolean;
  exit_code: number | null;
}

export type ClientMsg =
  | { type: 'hello'; token: string }
  | { type: 'spawn'; program: Program; cwd: string | null; cols: number; rows: number }
  | { type: 'list' }
  | { type: 'attach'; session_id: SessionId }
  | { type: 'detach'; session_id: SessionId }
  | { type: 'input'; session_id: SessionId; data: string }
  | { type: 'resize'; session_id: SessionId; cols: number; rows: number }
  | { type: 'kill'; session_id: SessionId }
  | { type: 'shutdown' };

export type ServerMsg =
  | { type: 'welcome'; supervisor_version: string }
  | { type: 'spawned'; session: SessionInfo }
  | { type: 'sessions'; sessions: SessionInfo[] }
  | { type: 'attached'; session: SessionInfo }
  | { type: 'exited'; session_id: SessionId; exit_code: number | null }
  | { type: 'error'; message: string };

export const msg = {
  hello: (token: string): ClientMsg => ({ type: 'hello', token }),
  spawn: (program: Program, cwd: string | null, cols: number, rows: number): ClientMsg => ({ type: 'spawn', program, cwd, cols, rows }),
  list: (): ClientMsg => ({ type: 'list' }),
  attach: (session_id: SessionId): ClientMsg => ({ type: 'attach', session_id }),
  detach: (session_id: SessionId): ClientMsg => ({ type: 'detach', session_id }),
  input: (session_id: SessionId, data: string): ClientMsg => ({ type: 'input', session_id, data }),
  resize: (session_id: SessionId, cols: number, rows: number): ClientMsg => ({ type: 'resize', session_id, cols, rows }),
  kill: (session_id: SessionId): ClientMsg => ({ type: 'kill', session_id }),
  shutdown: (): ClientMsg => ({ type: 'shutdown' }),
};

/** Binary PTY output frame: `[session_id u32 LE][bytes…]`. */
export function decodeOutput(frame: ArrayBuffer): { sessionId: SessionId; data: Uint8Array } | null {
  if (frame.byteLength < 4) return null;
  return { sessionId: new DataView(frame).getUint32(0, true), data: new Uint8Array(frame, 4) };
}
```

`src/keys.ts`
```ts
export type KeyAction = 'copy' | 'paste' | 'passthrough';

export interface KeyLike {
  type: string;
  key: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
}

/**
 * Windows Terminal conventions. Ctrl+C copies only when text is selected — otherwise it must reach the
 * process as ^C. Ctrl+Shift+C likewise copies only a selection. Ctrl+V / Ctrl+Shift+V paste. Ctrl+Alt is
 * AltGr on many layouts and is never intercepted.
 */
export function clipboardAction(e: KeyLike, hasSelection: boolean): KeyAction {
  if (e.type !== 'keydown' || !e.ctrlKey || e.altKey || e.metaKey) return 'passthrough';
  const k = e.key.toLowerCase();
  if (k === 'c') return hasSelection ? 'copy' : 'passthrough';
  if (k === 'v') return 'paste';
  return 'passthrough';
}
```

**Step 4:** `pnpm test` → PASS (9 tests). `pnpm typecheck` → clean (expect an error only about `src/main.ts` missing until Task 11; if `include` makes that fail, fine to defer).

**Step 5:** commit `feat(desktop): frontend protocol + clipboard key policy`.

**As built (2026-11-22).** The code in `apps/desktop/src` supersedes the snippets above where they differ:
- **Shared contract in both directions.** Two new fixtures sit next to `client_msgs.json`: `crates/kaava-ipc/fixtures/server_msgs.json` and `output_frames.json`. `crates/kaava-ipc/tests/server_contract.rs` checks them against serde and `encode_output`/`decode_output`. It reads the full list of `ServerMsg` tags from serde's own derive (the "expected one of …" list in the error for an unknown tag), so a new variant with no fixture entry fails the test without anyone updating a count. `protocol.test.ts` checks the same files.
- **`parseServerMsg(text)`.** It validates a control frame and returns `ServerMsg | null`. Use it in place of `JSON.parse(..) as ServerMsg`. `UNAUTHORIZED` is the exact refusal string.
- **`decodeOutput` returns a view.** Its payload is a `Uint8Array` view into the received buffer, so there is no copy and no per-byte work. A test asserts this.
- **Keyboard parity: `encodeKey(ev, win32InputMode)` in `keys.ts`.** ConPTY's first output is `ESC[?9001h`, which requests win32-input-mode. Windows Terminal honours it; xterm.js 6.0 cannot. Plain VT loses Shift+Enter (it becomes `\r`) and Ctrl+Space (it becomes NUL, read as Ctrl+Shift+2). Once ConPTY has seen a win32 record, it also holds back a lone trailing ESC, or an incomplete introducer such as `ESC [`, and a held ESC turns the next key into Alt+key (Esc then z arrives as Alt+z). `ESC x` itself is dispatched at once. So every key press that is not plain text is sent as the record Windows Terminal sends, `CSI Vk;Sc;Uc;Kd;Cs;Rc _`, as a key-down then key-up pair. Text, IME, dead keys, AltGr and paste stay with xterm.js. This was verified against the real ConPTY with `[Console]::ReadKey`: Shift+Enter gives PSReadLine's AddLine, win32 Ctrl+C interrupts `Start-Sleep`, and Esc, Alt+x and Alt+[ are not delayed.
- **`clipboardAction` follows Windows Terminal's defaults.** Ctrl+C, Ctrl+Shift+C and Ctrl+Insert copy only when there is a selection; otherwise the key goes to the app, as in WT, where the copy binding is left unhandled. Ctrl+V, Ctrl+Shift+V and Shift+Insert paste. Ctrl+Shift+Insert is not bound in WT's `defaults.json`, so it goes to the app. Letters are matched by virtual key, so the bindings also work on non-Latin layouts.
- **`encodeKey` details.** Ctrl+letter takes its control character from the virtual key, as conhost's `_makeCtrlChar(key.virtualKey)` does, so Russian Ctrl+С is ^C. Ctrl+Alt counts as AltGr only when it typed a character. Real Ctrl+Alt+A on a US layout is a record with no character and `LEFT_CTRL|LEFT_ALT`, and AltGr is reported as `LEFT_CTRL|RIGHT_ALT` (from `getModifierState('AltGraph')`). Keys with no virtual key, a virtual key of 0xFF or more, or no known scan code (media keys, F13–F24, Unidentified) send no record, as in WT's `Terminal::SendKeyEvent`.
- **`leaveToOs(ev)`.** Alt+F4 and Alt+Space are WT's closeWindow and openSystemMenu bindings, so the key handler returns false for them without calling `preventDefault`, and the OS acts on them. Check it before `encodeKey`: a null from `encodeKey` alone means "give it to xterm.js".
- **`filterPaste(text)`.** It filters a paste the way Windows Terminal's `FilterStringForPaste` does: CRLF and LF become CR, and C0 controls except tab, DEL and C1 controls are removed. Task 11 reads the clipboard, filters it, then calls `term.paste()`, which adds the bracketing. xterm.js does not filter pastes itself.
- **Results:** `pnpm test` passes 137 tests (92 of them check the key table entry by entry against Microsoft's set-1 scan-code table), and `pnpm typecheck` is clean.

**As built: kitty keyboard protocol (2026-11-23, with the bundled OpenConsole).** Windows Terminal parity for modified keys such as Shift+Enter (Native process parity item 6):
- **`kitty.ts`** is a port of WT 1.25's kitty encoder (microsoft/terminal `terminalInput.cpp`: `HandleKey` from where the flags are non-zero, `_encodeKitty`, `_getKittyFunctionalKeyCode`, `_encodeRegular`, `_formatEncodingHelper`, `_formatFallback`, the `KeyboardHelper` lookups and the US base-key table), all five flags (1 disambiguate, 2 event types, 4 alternate keys, 8 all keys as escape codes, 16 associated text). It is pure: a Windows key event (vk, scan code, uChar, control key state, down/up, repeat) and a layout lookup in, the bytes out. `kitty.test.ts` mirrors `ut_adapter/kittyKeyboardProtocol.cpp`: all 132 rows of its table with their literal expected strings (under the AZERTY layout the WT test uses, answered by a stub of ToUnicodeEx for the keys it presses), its repeat, dead-key and US-base-key tests, plus what Claude Code gets with its flags (5): Shift+Enter `CSI 13;2u`, Enter `\r`, Ctrl+C `CSI 99;5u`, Esc `CSI 27u`. Not ported (documented in the file): WT's own repeat detection (the browser's `KeyboardEvent.repeat` is used), VK_PACKET, surrogate halves, the 50 ms Ctrl+AltGr timing, input modes other than DECCKM.
- **Precedence as in WT** (`keyhandler.ts` `decideKey`): WT's bindings first (Alt+F4 / Alt+Space to the OS, copy with a selection, paste), then, if the session's kitty flags are not 0, the kitty encoder for every key (Ctrl+letter, Esc and the keypad included), and only otherwise the win32-input-mode encoder. Kitty bytes are sent raw (OpenConsole passes an unknown `CSI … u` to the app as typed characters, as under WT). Key presses that type text (printable, no Ctrl/Alt, not the keypad; AltGr characters), IME composition and dead keys are still left to xterm.js unless flag 8 asks for every key: WT's encoder sends exactly that text for them. A key the encoder sends nothing for (a modifier press without flag 8, Alt+Numpad digits) is swallowed (`none`).
- **Key releases are real** (flag 2): the key handler sees `keyup` and, with flag 2, sends WT's release sequence (`;1:3`) when the key is released; auto-repeat is event type 2. The win32-input-mode path still sends its key-up with the key-down (unchanged gap).
- **The layout** (`keys.ts` `browserLayout`): WT asks ToUnicodeEx for the key's base and shifted characters. A browser cannot, so: `e.key` for the state the key was pressed in; the Keyboard Map API (`navigator.keyboard.getLayoutMap()`, refreshed on window focus) for the unshifted character; a letter's case from Shift / Caps Lock; a non-letter's shifted character only when it was pressed with Shift; without a layout map, the VK's letter or digit, else the US character. `kittyKey` adds the keys the win32 table lacks (left/right Shift/Ctrl/Alt/Win, the lock keys, PrintScreen, F13–F24) with WT's scan codes and enhanced bits.
- **The flags** come from the supervisor's tracking (Task 8): `attached.kitty_flags` and `kitty` messages. `SessionView.kittyFlags` applies each through xterm.js's write callback, in order with the output (a resync's flags win over a change still queued from before it), and survives `term.reset()`; reattach and a restarted frontend get them from `attached`.
- **`CSI ? u` is answered live** by `SessionView.onKittyQuery` (registered in the parser before the reply guard): `CSI ? flags u` through `onData`, so it goes out in order with xterm.js's own replies. Claude Code sends `CSI ? u` then DA1 and enables kitty only if this reply comes first; a test on a real xterm.js checks the order. Only for a supervisor whose `welcome.features` lists `kitty`: an older one's inbox conhost swallows the protocol, so answering would make the app think kitty is on. `CSI ? N u` (a report, with a parameter) is not a query.
- **Replay guard**: kitty's `CSI ? u` is swallowed in replays too. And every replay is now guarded, the first replay of a session this client spawned included: the supervisor answers what reached no client (Task 7), so the old exception (answer the first replay, "no terminal has seen it") would now answer twice. The `spawnedHere` parameter is gone.
- **Results:** `pnpm test` passes 412 tests (the end-to-end test below is skipped unless asked for), `pnpm typecheck` is clean (`src/testing/node-e2e.d.ts` declares the few Node APIs the end-to-end test uses; there is no `@types/node`). Mutation-checked: each of 18 deliberate breaks in `kitty.ts`, `keyhandler.ts`, `keys.ts`, `session.ts`, `replyguard.ts`, `protocol.ts` and `prepare-supervisor-lib.mjs` fails a test.
- **End to end, real Claude Code** (`src/claude.e2e.test.ts`, opt-in: `KAAVA_E2E_SUPERVISOR=<a kaava-supervisor.exe with the bundle beside it> KAAVA_E2E_STATE=<scratch dir> npx vitest run src/claude.e2e.test.ts`). It starts its own supervisor, opens a shell session over the real protocol on a real xterm.js (jsdom, origin `http://tauri.localhost`) wired exactly as `main.ts` wires it, and simulates only the keyboard, through `decideKey`. Run on 2026-11-23 with Claude Code 2.1.330 `--safe-mode` (logged in as it already was; the only submitted input is `/help`): with the flags at 0, Enter to start Claude was a win32 key record; Claude probed `CSI ? u` and DA1, our `CSI ? 0 u` reply went out first, and 1.7 s after Enter it pushed `CSI > 5 u` (the supervisor's `kitty` message set the tab's flags to 5). Then `xx`, **Shift+Enter (`CSI 13;2u`)**, `yy` showed `> xx` / `  yy` on two lines with nothing submitted; Ctrl+C (`CSI 99;5u`) cleared the prompt; `/help` + **Enter (`\r`) submitted** and opened Claude's help; **Esc (`CSI 27u`)** closed it; two Ctrl+C exited Claude, which popped its flags (the tab's flags back to 0) and left the PowerShell prompt. That is how the same keys behave in Windows Terminal.

---

### Task 11: Tauri shell + terminal UI

**Files:**
- Create: `apps/desktop/index.html`, `apps/desktop/src/main.ts`, `apps/desktop/src/styles.css`
- Create: `apps/desktop/src-tauri/{Cargo.toml, build.rs, tauri.conf.json, capabilities/default.json, src/main.rs, src/lib.rs, icons-src/kaava.svg}`
- Generate: `apps/desktop/src-tauri/icons/*`
- Modify: root `Cargo.toml` — re-add `apps/desktop/src-tauri` to members

`src-tauri/Cargo.toml`
```toml
[package]
name = "kaava-desktop"
version.workspace = true
edition.workspace = true

[lib]
name = "kaava_desktop_lib"
crate-type = ["rlib"]

[build-dependencies]
tauri-build = { version = "2", features = [] }

[dependencies]
kaava-ipc = { path = "../../../crates/kaava-ipc" }
tauri = { version = "2", features = [] }
```

`src-tauri/build.rs`
```rust
fn main() {
    tauri_build::build()
}
```

`src-tauri/src/main.rs`
```rust
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    kaava_desktop_lib::run()
}
```

`src-tauri/src/lib.rs`
```rust
use kaava_ipc::{Endpoint, launcher, paths};

const SUPERVISOR_EXE: &str = "kaava-supervisor.exe";

/// Finds the running supervisor or launches the one that sits next to this executable.
#[tauri::command]
async fn ensure_supervisor() -> Result<Endpoint, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let state_dir = paths::state_dir().map_err(|e| e.to_string())?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(SUPERVISOR_EXE);
        // 25 s: a launch while a previous supervisor shuts down (~9 s) waits for its lock (≤ 20 s).
        launcher::ensure_supervisor(&state_dir, &exe, launcher::DEFAULT_READY_TIMEOUT)
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![ensure_supervisor])
        .run(tauri::generate_context!())
        .expect("error while running Kaava");
}
```

`src-tauri/tauri.conf.json`
```json
{
  "$schema": "https://schema.tauri.app/config/2",
  "productName": "Kaava",
  "version": "0.0.1",
  "identifier": "ai.kaava.desktop",
  "build": {
    "beforeDevCommand": "cargo build -p kaava-supervisor && pnpm dev",
    "devUrl": "http://localhost:1420",
    "beforeBuildCommand": "cargo build -p kaava-supervisor --release && pnpm build",
    "frontendDist": "../dist"
  },
  "app": {
    "windows": [{ "label": "main", "title": "Kaava", "width": 1280, "height": 820, "minWidth": 720, "minHeight": 480 }],
    "security": {
      "csp": "default-src 'self'; connect-src 'self' ipc: http://ipc.localhost ws://127.0.0.1:*; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:"
    }
  },
  "bundle": {
    "active": false,
    "icon": ["icons/32x32.png", "icons/128x128.png", "icons/128x128@2x.png", "icons/icon.ico"]
  }
}
```

`src-tauri/capabilities/default.json`
```json
{
  "$schema": "../gen/schemas/desktop-schema.json",
  "identifier": "default",
  "description": "Main window",
  "windows": ["main"],
  "permissions": ["core:default"]
}
```

`src-tauri/icons-src/kaava.svg` (placeholder mark: gold K on navy)
```svg
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024">
  <rect width="1024" height="1024" rx="200" fill="#0b1120"/>
  <path d="M330 250h110v230l190-230h135L560 500l225 274H648L440 520v254H330z" fill="#d6b25e"/>
</svg>
```
Generate icons: `cd apps/desktop; pnpm tauri icon src-tauri/icons-src/kaava.svg`. If SVG input is rejected, render a 1024 px PNG with Python/Pillow and pass that instead.

`index.html`
```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>Kaava</title>
  </head>
  <body>
    <header class="toolbar">
      <span class="brand">Kaava</span>
      <div id="tabs" class="tabs" role="tablist"></div>
      <button id="new-claude" class="action" type="button">+ Claude</button>
      <button id="new-shell" class="action" type="button">+ Shell</button>
      <input id="cwd" class="cwd" placeholder="Working directory (blank = home)" spellcheck="false" />
    </header>
    <main id="panes" class="panes"></main>
    <footer class="statusbar"><span id="status">Starting…</span></footer>
    <script type="module" src="/src/main.ts"></script>
  </body>
</html>
```

`src/styles.css`
```css
:root {
  --surface-0: #070b16;
  --surface-1: #0b1120;
  --surface-2: #131b2e;
  --border: #1f2a40;
  --text-primary: #e6dfcf;
  --text-secondary: #9aa3b5;
  --accent: #d6b25e;
  --font-ui: "Segoe UI Variable", "Segoe UI", system-ui, sans-serif;
  --font-mono: "Cascadia Mono", "Cascadia Code", Consolas, monospace;
}
* { box-sizing: border-box; }
html, body { height: 100%; margin: 0; }
body {
  display: grid;
  grid-template-rows: auto 1fr auto;
  background: var(--surface-0);
  color: var(--text-primary);
  font: 13px/1.4 var(--font-ui);
}
.toolbar { display: flex; align-items: center; gap: 8px; padding: 6px 10px; background: var(--surface-1); border-bottom: 1px solid var(--border); }
.brand { color: var(--accent); font-weight: 600; letter-spacing: 0.04em; margin-right: 8px; }
.tabs { display: flex; gap: 4px; flex: 1; min-width: 0; overflow-x: auto; }
.tab {
  display: flex; align-items: center; gap: 8px; padding: 5px 10px;
  border: 1px solid transparent; border-radius: 6px; background: transparent;
  color: var(--text-secondary); font: inherit; cursor: pointer; white-space: nowrap;
}
.tab.active { background: var(--surface-2); border-color: var(--border); color: var(--text-primary); box-shadow: inset 0 -2px 0 var(--accent); }
.tab.exited .label { text-decoration: line-through; opacity: 0.6; }
.tab .close { opacity: 0.5; padding: 0 2px; }
.tab .close:hover { opacity: 1; color: var(--accent); }
.action { padding: 5px 10px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface-2); color: var(--text-primary); font: inherit; cursor: pointer; }
.action:hover { border-color: var(--accent); }
.cwd { width: 280px; padding: 5px 8px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface-0); color: var(--text-primary); font: 12px/1.4 var(--font-mono); }
.panes { position: relative; min-height: 0; background: var(--surface-1); }
.pane { position: absolute; inset: 0; padding: 6px 4px 0 10px; display: none; }
.pane.active { display: block; }
.statusbar { padding: 3px 10px; background: var(--surface-1); border-top: 1px solid var(--border); color: var(--text-secondary); font-size: 12px; }
:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
```

`src/main.ts`
```ts
import { invoke } from '@tauri-apps/api/core';
import { Terminal, type ITheme } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { WebglAddon } from '@xterm/addon-webgl';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import '@xterm/xterm/css/xterm.css';
import './styles.css';
import { decodeOutput, msg, type ClientMsg, type Program, type ServerMsg, type SessionInfo } from './protocol';
import { clipboardAction } from './keys';

// `started` is a u64 above 2^53, so it arrives rounded: never compare it here (only Rust does).
interface Endpoint { port: number; token: string; pid: number; started: number }
interface Tab { info: SessionInfo; term: Terminal; fit: FitAddon; pane: HTMLDivElement; button: HTMLButtonElement; webgl: WebglAddon | null }

const NAVY_GOLD: ITheme = {
  background: '#0b1120', foreground: '#e6dfcf', cursor: '#d6b25e', cursorAccent: '#0b1120', selectionBackground: '#d6b25e44',
  black: '#1b2233', red: '#e06c75', green: '#98c379', yellow: '#d6b25e', blue: '#61afef', magenta: '#c678dd', cyan: '#56b6c2', white: '#d7d2c4',
  brightBlack: '#5c6370', brightRed: '#ef8891', brightGreen: '#b5e08f', brightYellow: '#e8c97a', brightBlue: '#82c3ff', brightMagenta: '#dd9bf0', brightCyan: '#7fd3dc', brightWhite: '#ffffff',
};
const DEFAULT_SIZE = { cols: 120, rows: 32 };

const tabsEl = document.querySelector<HTMLDivElement>('#tabs')!;
const panesEl = document.querySelector<HTMLDivElement>('#panes')!;
const statusEl = document.querySelector<HTMLSpanElement>('#status')!;
const cwdInput = document.querySelector<HTMLInputElement>('#cwd')!;

const tabs = new Map<number, Tab>();
let activeId: number | null = null;
let socket: WebSocket | null = null;
let restored = false;
let welcomed = false; // on the current socket
let attempts = 0; // connects since the last welcome
const MAX_ATTEMPTS = 3;

const send = (m: ClientMsg): void => {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify(m));
};
const setStatus = (text: string): void => { statusEl.textContent = text; };
const activeTab = (): Tab | undefined => (activeId === null ? undefined : tabs.get(activeId));

function createTab(info: SessionInfo): Tab {
  const existing = tabs.get(info.session_id);
  if (existing) return existing;

  const pane = document.createElement('div');
  pane.className = 'pane';
  panesEl.appendChild(pane);

  const term = new Terminal({
    allowProposedApi: true, cursorBlink: true, fontSize: 14, scrollback: 10_000, theme: NAVY_GOLD,
    fontFamily: '"Cascadia Mono", "Cascadia Code", Consolas, monospace', // canvas renderers can't read CSS vars
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new Unicode11Addon());
  term.unicode.activeVersion = '11';
  term.open(pane);
  const current = activeTab();
  if (current) term.resize(current.term.cols, current.term.rows); // replay into the right width

  term.attachCustomKeyEventHandler((ev) => {
    const action = clipboardAction(ev, term.hasSelection());
    if (action === 'copy') {
      void navigator.clipboard.writeText(term.getSelection());
      term.clearSelection();
      ev.preventDefault();
      return false;
    }
    // Returning false without preventDefault lets the browser fire a native paste event,
    // which xterm turns into a (bracketed) paste.
    if (action === 'paste') return false;
    return true;
  });
  term.onData((data) => send(msg.input(info.session_id, data)));
  term.onResize(({ cols, rows }) => send(msg.resize(info.session_id, cols, rows)));

  const button = document.createElement('button');
  button.className = 'tab';
  button.type = 'button';
  const label = document.createElement('span');
  label.className = 'label';
  label.textContent = info.title;
  const close = document.createElement('span');
  close.className = 'close';
  close.textContent = '×';
  close.title = 'Kill session (click again to close an exited tab)';
  button.append(label, close);
  tabsEl.appendChild(button);

  const tab: Tab = { info, term, fit, pane, button, webgl: null };
  tabs.set(info.session_id, tab);
  button.addEventListener('click', () => activate(info.session_id));
  close.addEventListener('click', (e) => {
    e.stopPropagation();
    send(msg.kill(info.session_id));
    if (!tab.info.alive) removeTab(info.session_id);
  });
  return tab;
}

function removeTab(id: number): void {
  const tab = tabs.get(id);
  if (!tab) return;
  tab.term.dispose();
  tab.pane.remove();
  tab.button.remove();
  tabs.delete(id);
  if (activeId === id) {
    activeId = null;
    const next = tabs.keys().next();
    if (!next.done) activate(next.value);
  }
}

function activate(id: number): void {
  const tab = tabs.get(id);
  if (!tab) return;
  activeId = id;
  for (const t of tabs.values()) {
    const shown = t === tab;
    t.pane.classList.toggle('active', shown);
    t.button.classList.toggle('active', shown);
    // Browsers cap WebGL contexts (~16 per page). Only the visible terminal holds one; hidden
    // terminals are paused by xterm (no rendering) and keep parsing output cheaply.
    if (!shown && t.webgl) {
      t.webgl.dispose();
      t.webgl = null;
    }
  }
  if (!tab.webgl) {
    try {
      const gl = new WebglAddon();
      gl.onContextLoss(() => {
        gl.dispose();
        if (tab.webgl === gl) tab.webgl = null;
      });
      tab.term.loadAddon(gl);
      tab.webgl = gl;
    } catch (err) {
      console.warn('WebGL unavailable; using DOM renderer', err);
    }
  }
  tab.fit.fit();
  tab.term.focus();
}

function spawn(program: Program): void {
  const cwd = cwdInput.value.trim();
  try { localStorage.setItem('kaava.cwd', cwd); } catch { /* storage unavailable */ }
  const size = activeTab()?.term ?? DEFAULT_SIZE;
  send(msg.spawn(program, cwd || null, size.cols, size.rows));
}

function restore(sessions: SessionInfo[]): void {
  if (sessions.length === 0) { spawn('claude'); return; }
  for (const s of sessions) createTab(s);
  activate(sessions[0].session_id);
  const { cols, rows } = activeTab()!.term;
  for (const t of tabs.values()) t.term.resize(cols, rows);
  for (const s of sessions) send(msg.attach(s.session_id));
}

function onServer(m: ServerMsg): void {
  switch (m.type) {
    case 'welcome':
      welcomed = true;
      attempts = 0;
      setStatus(`Connected · supervisor ${m.supervisor_version}`);
      send(msg.list());
      break;
    case 'sessions':
      if (!restored) { restored = true; restore(m.sessions); }
      break;
    case 'spawned': // replies to concurrent spawns may arrive in any order
      createTab(m.session);
      activate(m.session.session_id);
      send(msg.attach(m.session.session_id));
      break;
    case 'attached': {
      // The reply to an attach, or an unsolicited resync of a session the client fell behind on:
      // either way the replay of the whole scrollback comes next, so start from a clean terminal.
      const tab = tabs.get(m.session.session_id);
      if (tab) {
        tab.term.reset();
        tab.info = m.session;
        send(msg.resize(m.session.session_id, tab.term.cols, tab.term.rows));
      }
      break;
    }
    case 'exited': {
      const tab = tabs.get(m.session_id);
      if (tab) {
        tab.info = { ...tab.info, alive: false, exit_code: m.exit_code };
        tab.button.classList.add('exited');
        const code = m.exit_code === null ? '' : ` with code ${m.exit_code}`;
        tab.term.write(`\r\n\x1b[2m[process exited${code}]\x1b[0m\r\n`);
      }
      break;
    }
    case 'error':
      if (!welcomed) { staleEndpoint(); break; } // our token was refused
      setStatus(`Error: ${m.message}`);
      break;
  }
}

/** The endpoint did not welcome our token — the connection closed, or the reply was an `error`,
 * before `welcome`. It was stale: a supervisor that has since stopped, or another process on its
 * old port, or a file being restored by the supervisor. Ask the launcher again, which relaunches
 * the supervisor if needed. The wait outlasts the supervisor's 2 s endpoint-file check. */
function staleEndpoint(): void {
  const ws = socket;
  socket = null; // its close event is now ignored
  ws?.close();
  if (attempts >= MAX_ATTEMPTS) { setStatus('Could not connect to the supervisor; restart Kaava to retry.'); return; }
  setStatus('Supervisor endpoint was stale; reconnecting…');
  setTimeout(() => void connect(), 2500);
}

async function connect(): Promise<void> {
  attempts += 1;
  welcomed = false;
  setStatus('Starting supervisor…');
  let ep: Endpoint;
  try {
    ep = await invoke<Endpoint>('ensure_supervisor');
  } catch (err) {
    setStatus(`Supervisor failed to start: ${String(err)}`);
    return;
  }
  const ws = new WebSocket(`ws://127.0.0.1:${ep.port}`);
  ws.binaryType = 'arraybuffer';
  socket = ws;
  ws.addEventListener('open', () => send(msg.hello(ep.token)));
  ws.addEventListener('message', (ev) => {
    if (typeof ev.data === 'string') { onServer(JSON.parse(ev.data) as ServerMsg); return; }
    const frame = decodeOutput(ev.data as ArrayBuffer);
    if (frame) tabs.get(frame.sessionId)?.term.write(frame.data); // no tab: unknown or detached, dropped
  });
  ws.addEventListener('close', () => {
    if (socket !== ws) return; // superseded by a reconnect
    if (!welcomed) { staleEndpoint(); return; }
    setStatus('Disconnected from supervisor — sessions keep running; restart Kaava to reattach.');
  });
}

try { cwdInput.value = localStorage.getItem('kaava.cwd') ?? ''; } catch { /* storage unavailable */ }
document.querySelector('#new-claude')!.addEventListener('click', () => spawn('claude'));
document.querySelector('#new-shell')!.addEventListener('click', () => spawn('shell'));
new ResizeObserver(() => activeTab()?.fit.fit()).observe(panesEl);
void connect();
```

**Launch contract (from Tasks 3, 4 and 9 as built).**
- `kaava-supervisor.exe` must sit next to the desktop exe, and **`cargo build -p kaava-desktop` does not build it** (it is another package's binary). So the `beforeDevCommand` / `beforeBuildCommand` above build it first (`cargo build -p kaava-supervisor [--release]`; both land in the workspace `target\<profile>\`, next to `kaava-desktop.exe`). When building by hand, run `cargo build -p kaava-supervisor` as well.
- Pass `launcher::DEFAULT_READY_TIMEOUT` (25 s), never a shorter timeout: a launch during a previous supervisor's shutdown (~9 s) waits for its instance lock (up to `LOCK_WAIT`, 20 s).
- The endpoint is `{ port, token, pid, started }` (Task 3). The webview uses only `port` and `token`.
- **Staleness.** An endpoint can go stale between `ensure_supervisor` and the WebSocket handshake. A close, or an `error`, before `welcome` means exactly that: `main.ts` drops the socket and calls `ensure_supervisor` again (after 2.5 s, up to 3 attempts), which relaunches the supervisor if needed. A close *after* `welcome` is a disconnect, not staleness.
- **Dev workflow.** A running supervisor locks its exe, so rebuilding fails with "Access is denied" while one runs (it outlives `pnpm tauri dev` by design). `pnpm dev` / `pnpm build` handle this (`scripts/prepare-supervisor.mjs`, below): they stop the supervisor only when the build actually failed on its locked exe, with a warning. By hand: `target\debug\kaava-supervisor.exe stop` (it returns once the process has exited; with `KAAVA_STATE_DIR` set if the app was run with one). Stopping it ends every live session.

**Step 1:** `cargo build -p kaava-supervisor -p kaava-desktop` → compiles (first Tauri build takes several minutes).
**Step 2:** `cd apps/desktop; pnpm typecheck; pnpm test` → clean / PASS.
**Step 3:** `pnpm tauri dev` → window opens, status shows "Connected · supervisor 0.0.1", an `S01 · Claude Code` tab starts Claude in the home directory (or the cwd typed in the box).

Webview origin: the supervisor only accepts browser connections from the Kaava webview (Task 8). Under `pnpm tauri dev` the page comes from `devUrl`, origin `http://localhost:1420`; a built app on Windows serves it as `http://tauri.localhost` (Tauri 2's default; `https://tauri.localhost` if `app.windows[].useHttpsScheme` is set). All three are allowed. If the dev port or scheme changes, update `ALLOWED_ORIGINS` in `server.rs` too, or the handshake fails with 403.
**Step 4:** commit `feat(desktop): Tauri shell with xterm.js tabs attached to supervisor`.

**As built (2026-11-22).** The code in `apps/desktop` supersedes the snippets above where they differ:
- **Pure modules with tests.** `session.ts` (`SessionView`: one tab's attach / replay / resync / exit state, output and `exited` dropped unless attached, input to an exited session not sent, the win32-input-mode flag), `reconnect.ts` (`ConnectionPolicy`: the stale-endpoint retry, 2.5 s × 3, and the status text) and `keyhandler.ts` (`decideKey`: `leaveToOs` → `clipboardAction` → `encodeKey` → xterm.js). `main.ts` is only DOM and socket glue. Control frames go through `parseServerMsg`; output frames are `decodeOutput` views written straight to xterm.js.
- **`ensure_supervisor` returns `{ port, token }` only** (a `Connection`, no `Debug`); `pid` and `started` (a u64 above 2^53) never reach JavaScript. It runs on the blocking pool.
- **Every `attached` resets the terminal with RIS (`ESC c`) then `ESC[?25h` written into the stream** (`FULL_RESET`), so the reset is ordered after output xterm.js has queued but not parsed (a resync can arrive mid-stream). xterm.js 6's RIS leaves a hidden cursor hidden, hence `?25h`. The next frame is the replay: the server always sends it, header-only for an empty scrollback (`attachment_start` in `server.rs`).
- **Replies to replayed queries are swallowed in the parser** (`replyguard.ts`), not filtered in `onData`. xterm.js 6 emits real input without `onKey` (IME and dead-key compositions, `insertText` from the Win+. emoji panel, voice typing and the touch keyboard, wheel-to-arrows in the alt screen, Alt-click cursor moves), so a "user or not" filter dropped what the user typed during a replay. Now, while a replay is being parsed, parser handlers registered first take every query xterm.js answers and return true, so xterm.js never answers it, and every `onData` goes to the session. The queries, from xterm.js 6.0.0's sources (each non-user `triggerDataEvent`): DA1 `CSI c`, DA2 `CSI > c`, DSR/CPR `CSI n`, DECXCPR and other DEC DSRs `CSI ? n`, DECRQM `CSI Ps $ p` and `CSI ? Ps $ p`, the `CSI t` reports (14, 16, 18; 11, 13, 15, 19-21 too), OSC 4/10/11/12 with a `?` spec (sets still apply) and DECRQSS `DCS $ q`. xterm.js 6 answers neither DA3 `CSI = c` nor XTVERSION `CSI > q`; they are swallowed anyway. Focus reports answer a focus change, not a query, and pass. A replay counts from the moment xterm.js reaches it (an empty write's callback) until its own callback, so live output still queued ahead of a resync is answered. The first replay of a session this client spawned is not suppressed: no terminal has answered its queries yet. Tested against a real xterm.js `Terminal` in jsdom (`replyguard.test.ts`), including a composition, an `insertText` and `term.input` made from inside the parser mid-replay.
- **win32-input-mode is tracked per tab.** It starts on, survives resets, and follows ConPTY's `CSI ? 9001 h/l` through a parser hook that returns false. ConPTY clears it when a session ends.
- **Paste.** A capture-phase `paste` listener on each pane takes the text, runs `filterPaste`, calls `term.paste`, then calls `preventDefault` and `stopImmediatePropagation`. xterm.js's own unfiltered paste never runs. Ctrl+V, Ctrl+Shift+V and Shift+Insert return false without `preventDefault`, so WebView2 fires its native paste event. Copy writes only a non-empty selection. **Right-click** does what Windows Terminal does by default (`rightClickContextMenu` and `copyOnSelect` false; microsoft/terminal v1.25.3131.0 `ControlInteractivity::PointerPressed`): copy and clear the selection if there is one, otherwise paste (`navigator.clipboard.readText`, allowed without a prompt by `enable_clipboard_access`, then the same `pasteText` filter). When the app has turned on mouse reporting, the click is the app's unless Shift is held (`clipboard.ts`).
- **Pause and Ctrl+Break (`keys.ts`).** Pause is `VK_PAUSE` 0x13 with scan code 0x45, not extended. Ctrl+Break is `VK_CANCEL` 0x03 with scan code 0x46, extended, and uChar 0x03 (0 with Shift or Ctrl+Alt). It is recognised by keyCode, because Chromium reports code "Pause" for both. Sources: `MapVirtualKeyW(VK_CANCEL, MAPVK_VK_TO_VSC_EX)` = 0xE046 and `ToUnicodeEx` on this machine; Chromium `kCtrlPauseScanCode`; WT `terminalInput.cpp` (`[enhanced][0x46] = VK_CANCEL`); conhost `HandleGenericKeyEvent`, which raises CTRL_BREAK_EVENT for a VK_CANCEL key-down with Ctrl. Verified against the real supervisor: in `ping -t`, the record prints "Control-Break" and statistics. A Pause record suspends output until the next key, as in a console.
- **WebView2 browser shortcuts are off.** `tauri.conf.json` has `create: false` for the main window. `lib.rs` builds the window on `about:blank` and, through `with_webview` (webview2-com 0.39), sets `ICoreWebView2Settings3::SetAreBrowserAcceleratorKeysEnabled(false)` and `SetAreDefaultContextMenusEnabled(false)`. Only then does it navigate to the app, because WebView2 applies the accelerator setting from the next navigation. **Devtools in debug builds:** set `KAAVA_DEVTOOLS=1` before starting the exe. F12 and Ctrl+Shift+I are off.
- **Capabilities.** `build.rs` declares the app's two commands, `ensure_supervisor` and `find_supervisor` (the live endpoint or none; it never starts a supervisor), and the `default` capability grants only those and `opener:allow-open-url` scoped to `http://*` and `https://*` (no `core:default`; `file:`, `mailto:` and `ms-settings:` are refused, as is `reveal_item_in_dir`). The CSP adds `script-src 'self'`, `object-src 'none'`, `base-uri 'none'`, `form-action 'none'` and `frame-ancestors 'none'`. `devCsp` also allows Vite's HMR socket, `ws://localhost:1420`.
- **`beforeDevCommand` / `beforeBuildCommand` are `pnpm dev` / `pnpm build`.** Those run `scripts/prepare-supervisor.mjs`, which builds the supervisor next to the desktop exe for the same profile. It never stops a supervisor up front: a build with nothing to do succeeds while the exe runs. Only if cargo fails because `kaava-supervisor.exe` is in use, and the supervisor of this state directory (`KAAVA_STATE_DIR`, else `%LOCALAPPDATA%\Kaava`) runs that very exe (its image path), does it print a loud warning with the number of live sessions that end (asked with `list` over the endpoint), stop it and build again. A supervisor of another exe, or a lock it cannot explain, is reported and left alone. The decisions are pure functions (`prepare-supervisor-lib.mjs`, tested).
- **Tabs.** Resize and input are sent only for live, attached sessions; the server answers "session N has exited" otherwise. The PTY resize is a 75 ms trailing debounce (`resize.ts`); xterm.js refits live during a drag. A new session is spawned at the size its tab will have: a hidden, laid-out "measure" terminal is fitted for it (`spawnSize`), not 120×32. Only Windows icons are kept.
- **Reconnect** (`reconnect.ts`, `restore.ts`). A close after `welcome` (the server closes a connection on a message over 32 MiB, say) looks for the supervisor again with `find_supervisor` after 250 ms. If the same one serves (same token), the client reconnects, lists, and runs the restore path again: every tab is reattached and replayed, tabs for sessions started meanwhile are added, tabs whose session is no longer listed are shown as ended. If it is gone (`stop`, or killed) or another one serves, the tabs stay, marked ended ("[session ended: the supervisor is gone]" unless their exit was already shown), and the status says "The supervisor has stopped, and its sessions with it. + Claude or + Shell starts a new one."; the next new tab starts a supervisor (`ensure_supervisor`). A stopped supervisor is never restarted by itself, so a rebuild of its exe is not raced. **Input while the connection is down is dropped, not buffered**: the status line says "Typing is not sent until it is back." and the panes are dimmed. Keystrokes typed blind (an Enter, a Ctrl+C) replayed seconds later would do more harm than losing them.
- **Single instance.** `tauri-plugin-single-instance` (registered first): a second launch unminimizes, shows and focuses the running window, then exits.
- **Links** (`links.ts`). `@xterm/addon-web-links` makes plain URLs clickable, and the terminal's `linkHandler` handles OSC 8 hyperlinks (replacing xterm.js's `confirm()` + `window.open`). As in Windows Terminal (`_getHyperLinkForPointerPress`: left button with Ctrl; the docs: URLs are "clickable by pressing Ctrl"), only Ctrl+click opens a link, and only http/https, in the default browser via `tauri-plugin-opener`.
- **WebGL** (`webgl.ts`). Only the visible terminal holds a WebGL renderer. On a tab switch the new one is loaded before the others are disposed, so the glyph atlas they share is reused, and a disposed renderer's context is freed at once with `WEBGL_lose_context` (the addon's dispose only removes its canvas).
- **Bottom row.** `.pane` is `box-sizing: content-box`: FitAddon sizes the terminal from the pane's computed height, which under `border-box` includes its 6 px top padding, so the bottom row sat under the status bar (measured in the app: the screen ended 4 px below the panes with `border-box`, 12 px above with `content-box`).
- **Origin.** The built app on Windows connects from `http://tauri.localhost`, and `pnpm tauri dev` from `http://localhost:1420`, as seen in the WebSocket handshake. `lib.rs` works the URL out from the config as Tauri does (`app_url`: `devUrl` under `tauri dev`, else `http://tauri.localhost`, or `https://` with the window's `useHttpsScheme`), not a hard-coded string, and a test checks that every such origin is in `ALLOWED_ORIGINS` (a comment there points to it).
- **Smoke-tested** (`pnpm tauri build --debug --no-bundle`, `KAAVA_STATE_DIR` in a temp dir, WebView2 remote debugging): the exe starts the supervisor and spawns `S01 · Claude Code`. Typing, Enter, Shift+Enter (PSReadLine `>>`), Ctrl+Break and Ctrl+C through the page reach a shell. The window was closed, and then the process was killed: both times the supervisor and its sessions survived, and the relaunch reattached the same tabs with replays. Only the visible pane has a WebGL canvas. After `stop`, the tabs show as exited and the status says "Disconnected". F5 with the hardening removed reloaded the page; with it, F5, F12 and F3 did nothing.
- **Smoke-tested after the review fixes** (same setup, `WEBVIEW2_USER_DATA_FOLDER` in a temp dir, a shell session made before launch): the tab attached; `Input.insertText` (the emoji-panel path, with an emoji) and Enter reached the shell. Killing the UI and relaunching reattached all three tabs, input worked, and the replay held no stray `[?1;2c` or `R`. A second launch while the window was minimized exited (code 0) and restored the window (from a background shell Windows does not hand it the foreground; a launch from Explorer can). A 33 MiB paste made the server close the socket: the status went "Disconnected…; reconnecting…", then "Reconnected" 270 ms later, typing worked again and the paste never reached the shell. After `kaava-supervisor stop` the tabs showed as exited; after `Stop-Process` of a supervisor the tabs showed "[session ended: the supervisor is gone]"; the status was the same for both, and "+ Shell" then started a new supervisor whose S01 tab sat next to the old, ended S01. 30 quick tab switches left one WebGL canvas, in the visible pane, with no console warnings. The opener refused `file:`, `mailto:` and `ms-settings:` URLs. No processes were left.

**As built: bundled ConPTY, kitty keys, no console window (2026-11-23).**
- **The bundle next to the supervisor.** `scripts/prepare-supervisor.mjs` now builds into the target directory cargo uses (`CARGO_TARGET_DIR`, else `<repo>/target`; it used to assume the latter) and fails if `conpty.dll` or `OpenConsole.exe` is not next to `kaava-supervisor.exe` afterwards (the supervisor's `build.rs` puts them there; `supervisorExe` and `missingConpty` in `prepare-supervisor-lib.mjs` are tested). For an installer, `src-tauri/tauri.bundle.json` lists both as bundle resources at the install root, beside the app's executables (`pnpm tauri build --config src-tauri/tauri.bundle.json`; a Rust test checks it names exactly the vendored files). Bundling itself is still off (`bundle.active: false`), and the bundle does not yet carry `kaava-supervisor.exe` either (a Phase 1 packaging task): nothing here changed that.
- **Kitty keys in the window.** `main.ts` wires Task 10's pieces: `decideKey` gets the tab's kitty flags (only when `welcome.features` lists `kitty`), DECCKM and the layout map; the `none` decision is swallowed; `attached.kitty_flags` and `kitty` messages go to the tab's `SessionView`; the `CSI ? u` handler is registered before the reply guard.
- **Release builds build the release supervisor** (fix, 2026-11-23). `pnpm tauri build` used to leave `target\release\kaava-supervisor.exe` stale and the bundled ConPTY absent beside it: `prepare-supervisor.mjs` took `TAURI_ENV_DEBUG === 'false'` to mean release, but Tauri CLI 2 (2.12.6, checked with a `beforeBuildCommand` that printed its environment) sets `TAURI_ENV_DEBUG=true` for `tauri dev` and `tauri build --debug` and does not set it at all for a release build, so every release build built (and checked) the *debug* supervisor. Every hook gets `TAURI_ENV_PLATFORM`, `_ARCH`, `_FAMILY`, `_PLATFORM_VERSION` and `_TARGET_TRIPLE`. Now `supervisorProfile(env, argv)` (`prepare-supervisor-lib.mjs`, tested with those literal environments): `--release` / `--debug` on the command line decide; run by the Tauri CLI (any `TAURI_ENV_*`), release unless `TAURI_ENV_DEBUG` is `"true"`; by hand, debug. The script prints the profile it builds. Mutation-checked: the old `=== 'false'` test, ignoring the flags, and release when run by hand each fail a test. Verified with a real `pnpm tauri build --no-bundle` into a scratch target dir, after deleting `release\kaava-supervisor.exe`, `conpty.dll` and `OpenConsole.exe` there: "building the release kaava-supervisor", and all three are back (the two ConPTY files with the vendored SHA-256).
- **Hidden tabs stream only while light** (FEATURE_PAUSE, Task 8's "hidden tabs are paused", then "hidden tabs stream while light", which also fixed the client's stale-`attached` race, the duplicate exit line, the pause of an ended tab and a switch measure left armed). `main.ts`: after a restore (every welcome) the tab shown is attached and every other tab paused (`pause`, no replay); a tab switch pauses the tab left and resumes the tab shown; a spawned tab pauses the one it replaces. `SessionView` knows what this connection asked for (`stream()`, `pause()`): a paused view still writes output already on its way and answers its queries, takes `exited` (the button shows it) and, on `attached` with `catch_up`, keeps its terminal and appends the frame (guarded like a replay). `activity` marks a hidden tab's button with a dot (`.tab.activity`) until it is shown. A supervisor without the feature gets exactly the old messages (tested). Each switch to a paused tab is timed: a `kaava:switch` performance measure from the click to the catch-up parsed and the next frame drawn (`detail`: session and bytes), readable in devtools or over CDP.
- **The terminal wiring is tested as main.ts does it** (review fix): `main.test.ts` runs main.ts itself and checks that a `CSI ? u` in a replay is swallowed while a live one is answered once with the tab's flags (registering the kitty handler after the reply guard fails it), and that a supervisor without `kitty` gets only xterm.js's own DA1 reply.
- **No console window** (`fix(desktop): no console window in debug builds`). The debug `kaava-desktop.exe` was a console-subsystem app: it opened a second, black console window, and closing that window killed Kaava. It is a GUI app in every build now (`#![windows_subsystem = "windows"]`). At startup, any standard handle it lacks (stdout, stderr) is pointed at `desktop.log` in the state directory (`%LOCALAPPDATA%\Kaava`, or `KAAVA_STATE_DIR`), next to `supervisor.log`, so panics, `eprintln!` and Tauri's messages are kept; a log over 1 MiB starts afresh at the next launch, and a redirect it was started with (`2> err.txt`) is kept. The webview's own console is in devtools (`KAAVA_DEVTOOLS=1`).

---

### Task 12: Performance harness — load generator, echo-latency benchmark, CPU/memory sampler

**Files:**
- Create: `crates/kaava-supervisor/src/bin/kaava-loadgen.rs`
- Create: `crates/kaava-supervisor/tests/perf_echo.rs` (`#[ignore]` — a benchmark, run explicitly)
- Create: `scripts/perf-sample.ps1`

**Step 1: Load generator** — realistic synthetic terminal traffic.

```rust
//! Synthetic terminal load for benchmarks.
//!   kaava-loadgen claude-like [secs]  — in-place spinner/status redraw at 12 Hz plus a line every ~0.5 s
//!                                       (roughly an active Claude Code session)
//!   kaava-loadgen flood [secs]        — coloured log lines as fast as the console accepts (a test runner)
use std::{
    io::Write,
    time::{Duration, Instant},
};

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "claude-like".into());
    let limit = std::env::args().nth(2).and_then(|s| s.parse::<u64>().ok()).map(Duration::from_secs);
    let spinner = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
    let start = Instant::now();
    let mut out = std::io::stdout().lock();
    let mut i: u64 = 0;
    while limit.is_none_or(|l| start.elapsed() < l) {
        if mode == "flood" {
            let _ = writeln!(out, "\x1b[32m✓\x1b[0m case {i:>8} \x1b[2m({}ms)\x1b[0m src/module_{}/file.ts", i % 97, i % 13);
        } else {
            let _ = write!(
                out,
                "\r\x1b[2K\x1b[38;2;214;178;94m{}\x1b[0m Working… \x1b[2m({}s · {} tokens)\x1b[0m",
                spinner[(i % 10) as usize],
                start.elapsed().as_secs(),
                i * 37
            );
            if i % 6 == 0 {
                let _ = write!(out, "\r\x1b[2K\x1b[38;2;152;195;121m●\x1b[0m Reading src/components/file_{i}.tsx and updating imports\r\n");
            }
            let _ = out.flush();
            std::thread::sleep(Duration::from_millis(83));
        }
        i += 1;
    }
}
```

**Step 2: Echo-latency benchmark** — measures keystroke → echo through the whole supervisor path (WebSocket → ConPTY → conhost echo → reader → coalescer → WebSocket) while 8 Claude-like sessions and 1 flood are streaming to the same client. `cmd.exe`'s line editor echoes in conhost, so the number reflects Kaava + ConPTY, not PSReadLine.

`tests/perf_echo.rs`
```rust
mod common;

use std::{sync::Arc, time::{Duration, Instant}};

use common::{Client, Frame};
use kaava_ipc::{ClientMsg, Program, ServerMsg, SessionId};
use kaava_supervisor::{server::serve, session::SessionManager};
use tokio::{net::TcpListener, sync::Notify};

const LOADGEN: &str = env!("CARGO_BIN_EXE_kaava-loadgen");
const SAMPLES: usize = 300;

async fn spawn_shell(c: &mut Client, command: &str) -> SessionId {
    c.send(&ClientMsg::Spawn { program: Program::Shell, cwd: None, cols: 120, rows: 30 }).await;
    let ServerMsg::Spawned { session } = c.expect(|m| matches!(m, ServerMsg::Spawned { .. })).await else { unreachable!() };
    c.send(&ClientMsg::Attach { session_id: session.session_id }).await;
    c.send(&ClientMsg::Input { session_id: session.session_id, data: format!("{command}\r") }).await;
    session.session_id
}

/// Types one character at a time into `echo` and times until it comes back. Returns sorted latencies.
async fn measure(c: &mut Client, echo: SessionId) -> (Vec<Duration>, usize) {
    let mut lat = Vec::with_capacity(SAMPLES);
    let mut other_bytes = 0usize;
    for i in 0..SAMPLES {
        if i % 40 == 0 {
            c.send(&ClientMsg::Input { session_id: echo, data: "\x1b".into() }).await; // Esc clears cmd's line
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let ch = (b'a' + (i % 26) as u8) as char;
        let sent = Instant::now();
        c.send(&ClientMsg::Input { session_id: echo, data: ch.to_string() }).await;
        loop {
            match c.next().await {
                Frame::Output(id, data) if id == echo && data.contains(&(ch as u8)) => break,
                Frame::Output(id, data) if id != echo => other_bytes += data.len(),
                Frame::Closed => panic!("connection closed"),
                _ => {}
            }
        }
        lat.push(sent.elapsed());
    }
    lat.sort();
    (lat, other_bytes)
}

fn pct(sorted: &[Duration], p: f64) -> Duration {
    sorted[((sorted.len() as f64 - 1.0) * p).round() as usize]
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark: cargo test -p kaava-supervisor --release --test perf_echo -- --ignored --nocapture"]
async fn keystroke_echo_latency_under_load() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(serve(listener, "t".into(), Arc::new(SessionManager::new(4 << 20)), Arc::new(Notify::new())));
    let mut c = Client::connect(port, "t").await;

    let echo = spawn_shell(&mut c, "cmd.exe /q /k prompt $G").await;
    c.output_until(echo, ">").await;

    let (idle, _) = measure(&mut c, echo).await;

    for _ in 0..8 {
        spawn_shell(&mut c, &format!("& '{LOADGEN}' claude-like")).await;
    }
    spawn_shell(&mut c, &format!("& '{LOADGEN}' flood")).await;
    tokio::time::sleep(Duration::from_secs(3)).await; // let load reach steady state

    let started = Instant::now();
    let (loaded, bytes) = measure(&mut c, echo).await;
    let rate_kib = bytes as f64 / 1024.0 / started.elapsed().as_secs_f64();

    println!("idle   p50 {:?}  p95 {:?}  p99 {:?}", pct(&idle, 0.5), pct(&idle, 0.95), pct(&idle, 0.99));
    println!("loaded p50 {:?}  p95 {:?}  p99 {:?}  (other sessions streaming {rate_kib:.0} KiB/s)", pct(&loaded, 0.5), pct(&loaded, 0.95), pct(&loaded, 0.99));
    assert!(rate_kib > 50.0, "load generator did not produce meaningful load ({rate_kib:.0} KiB/s)");
    assert!(pct(&loaded, 0.95) <= Duration::from_millis(15), "p95 echo under load over budget");
    assert!(pct(&loaded, 0.99) <= Duration::from_millis(50), "p99 echo under load over budget");
}
```

Run: `cargo test -p kaava-supervisor --release --test perf_echo -- --ignored --nocapture`
Expected: prints idle and loaded percentiles; PASS within budget. If over budget, profile before touching thresholds (budgets are "Proposed" — change only with evidence, and record why).

**Step 3: CPU / memory sampler** — `scripts/perf-sample.ps1`, splits *app overhead* from *workload* so Kaava and VS Code are compared fairly.

```powershell
<#
.SYNOPSIS
  Samples CPU (% of one core) and working set for Kaava or VS Code, split into app overhead vs workload
  (shells, claude, conhost, anything the app launched).
.EXAMPLE
  .\scripts\perf-sample.ps1 -App kaava -Seconds 30
  .\scripts\perf-sample.ps1 -App vscode -Seconds 30
#>
param(
  [Parameter(Mandatory)][ValidateSet('kaava', 'vscode')][string]$App,
  [int]$Seconds = 30
)

$rootNames = if ($App -eq 'kaava') { @('kaava-desktop.exe', 'kaava-supervisor.exe') } else { @('Code.exe') }
$appNames = if ($App -eq 'kaava') { @('kaava-desktop.exe', 'kaava-supervisor.exe', 'msedgewebview2.exe') } else { @('Code.exe') }

$procs = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
$children = @{}
foreach ($p in $procs) {
  if (-not $children.ContainsKey($p.ParentProcessId)) { $children[$p.ParentProcessId] = [System.Collections.Generic.List[object]]::new() }
  $children[$p.ParentProcessId].Add($p)
}
$tree = @{}
$queue = [System.Collections.Generic.Queue[object]]::new()
$procs | Where-Object { $rootNames -contains $_.Name } | ForEach-Object { $queue.Enqueue($_) }
while ($queue.Count -gt 0) {
  $p = $queue.Dequeue()
  if ($tree.ContainsKey($p.ProcessId)) { continue }
  $tree[$p.ProcessId] = $p
  if ($children.ContainsKey($p.ProcessId)) { foreach ($c in $children[$p.ProcessId]) { $queue.Enqueue($c) } }
}
if ($tree.Count -eq 0) { throw "No $App processes are running." }

$before = @{}
foreach ($id in $tree.Keys) {
  $gp = Get-Process -Id $id -ErrorAction SilentlyContinue
  if ($gp) { $before[$id] = $gp.TotalProcessorTime }
}
Start-Sleep -Seconds $Seconds

$rows = foreach ($id in $before.Keys) {
  $gp = Get-Process -Id $id -ErrorAction SilentlyContinue
  if (-not $gp) { continue }
  [pscustomobject]@{
    Group = if ($appNames -contains $tree[$id].Name) { 'app overhead' } else { 'workload' }
    Name  = $tree[$id].Name
    Cpu   = ($gp.TotalProcessorTime - $before[$id]).TotalSeconds / $Seconds * 100
    MemMB = $gp.WorkingSet64 / 1MB
  }
}

"$App over $Seconds s (CPU is % of one core):"
$rows | Group-Object Group | ForEach-Object {
  [pscustomobject]@{
    Group          = $_.Name
    Processes      = $_.Count
    'CPU %'        = [math]::Round(($_.Group | Measure-Object Cpu -Sum).Sum, 1)
    'Working set MB' = [math]::Round(($_.Group | Measure-Object MemMB -Sum).Sum)
  }
} | Format-Table -AutoSize
$rows | Sort-Object Cpu -Descending | Select-Object -First 10 Group, Name,
  @{ n = 'CPU %'; e = { [math]::Round($_.Cpu, 1) } }, @{ n = 'MB'; e = { [math]::Round($_.MemMB) } } | Format-Table -AutoSize
```

**Step 4: Run the comparison** (record numbers in the results doc, Task 13):
1. Kaava (debug exe from Task 13 setup, or `--release` build for final numbers): open 8 shell tabs running `target\release\kaava-loadgen.exe claude-like` and 1 running `flood`; keep a **claude-like** tab visible. `.\scripts\perf-sample.ps1 -App kaava -Seconds 30`.
2. Same with only 1 hidden busy tab → compute the "1 → 8 hidden sessions" delta.
3. VS Code: 9 integrated terminals running the same loadgen commands, one visible. `.\scripts\perf-sample.ps1 -App vscode -Seconds 30`.

**Step 5:** commit `perf: load generator, echo-latency benchmark, overhead sampler`.

**As built (2026-11-22).** The code above is the original sketch. As built:
- **`kaava-loadgen`** (`src/bin/kaava-loadgen.rs`): `kaava-loadgen <claude-like|light|flood> [secs] [--seed N]`. The bytes are a pure function of mode, seed and frame number (SplitMix64; the elapsed time shown is virtual), so equal seeds give equal streams; only the pacing uses the clock (paced against the start, no drift). Added `light` (status redraw at 1 Hz, a line every 10 s: an agent that is waiting) for the 20-session scenario. A flood is one console write per line, as a test runner's is.
- **The echo benchmark is a binary, `kaava-echo-bench`**, not only a test: it connects to the supervisor of a state directory (`--state-dir`, default `KAAVA_STATE_DIR` / `%LOCALAPPDATA%\Kaava`) so it measures the real `kaava-supervisor.exe` process, and Task 13 can run it next to the UI. `tests/perf_echo.rs` (ignored) starts a supervisor in a temp dir and runs it in the plan's scenario. The client is synchronous tungstenite on a blocking socket with `TCP_NODELAY` (as Chromium); nothing is printed or allocated per sample beyond the latency into a preallocated vector; the input messages are serialized up front.
  - **What a sample is:** `Instant` (QPC) just before the `input` message is written → the first output frame of the visible session that shows that key *as text* has been read. Escape sequences are skipped by a small VT scanner (state carried across frames): `ESC[?25h` or `ESC[0m` contain letters and would otherwise match early. The visible session is PowerShell running `cmd.exe /d /k "prompt $Q$G"` (prompt `=>`, no letters; `=` would be a delimiter to cmd), so the echo is conhost's own line-editor echo. Each line types 40 distinct keys, then Esc clears it and the client waits for the session to go quiet, so a late repaint can only show keys already timed. `--trace` prints each matched frame.
  - **Scenarios:** each run measures `idle` first. `flood` (the gate): 8 claude-like + 1 flood hidden, all attached on the same connection. `agents`: 20 sessions, 1 visible + 3 claude-like + 8 light + 8 idle shells (all configurable). `all`: both. `switch` (added with the review fixes): a busy hidden tab, overrun behind a slow client, is shown; gated on exactly one resync and then streaming (`--switch-burst-kib`, `--switch-kibps`, `--switch-secs`; loadgen's `flood --kibps N --burst-kib N` makes the busy tab). Defaults: 300 samples, 30 ms between keys (the client keeps reading during the gap), 3 s settle. `--hold-secs N` keeps each load running after measuring, for `perf-sample.ps1`. Sessions it spawned are killed at the end (`--keep` leaves them).
  - **Slow UI model:** a client that reads as fast as it can never builds a backlog, so it never exercises the 8 MiB cap / resync (Task 8). `--consume-mibps X` and `--frame-cost-us N` make the client spin `N µs + len / X` after each output frame without reading the socket, as a busy webview main thread would. Resyncs are counted per role (an `Attached` after the first one for a session).
  - **Output:** p50/p95/p99/max and n; hidden bytes/s, frames/s and mean frame size per role; resyncs per role; the client's own CPU; PASS/FAIL against p95 ≤ 15 ms and p99 ≤ 50 ms (a gate in `flood`; shown as "budget, not a plan gate" elsewhere). Added with the output-path fix: the idle case is gated too, p95 ≤ 1 ms and p99 ≤ 5 ms (an echo held for the 1 ms coalescing window fails it: with the quiet bypass removed, idle measured 1.69 / 1.81 ms p50 / p95); the client sends `focus` for the visible session when `welcome` lists it, as the UI does (`--no-focus` models an older client); `perf_echo` also runs the slow-client case (2 MiB/s + 30 µs per message). Exit code 1 if a gate fails, 2 on error. Percentiles are nearest-rank in integer arithmetic.
- **`scripts/perf-sample.ps1`** is a driver over pure functions in `scripts/perf-lib.ps1`, tested by `scripts/perf-lib.tests.ps1` (plain PowerShell; `cargo test -p kaava-supervisor --test perf_sample_script` runs it). `-App kaava|vscode|wt`. Each snapshot is one `Win32_Process` query (parent pid, creation time, kernel+user time, working set, private bytes together). Groups: **UI** (kaava-desktop + its msedgewebview2 tree; all of Code.exe incl. extension hosts and their helpers such as language servers and git; WindowsTerminal.exe), **Supervisor**, **Console hosts** (conhost/OpenConsole), **Programs** (shells, claude, loadgen and children). The tree is walked by parent pid and a child counts only if it was created no earlier than its parent; a pid with unknown creation time is not followed. A pty owner's (supervisor, VS Code's pty host, WT) non-app children are sessions. CPU is the kernel+user delta between the first and last snapshot (same pid *and* creation time; a process born in the window counts all its CPU, one that exited is reported as lost) over the measured wall time between the snapshot midpoints. Working set and private bytes are reported separately, at the end and as the most seen at any snapshot (`-Interval`, default 5 s). For Kaava, the supervisor is the one named by the state dir's endpoint file (pid + creation time checked), `-DesktopPid` narrows the UI. Kaava gates: overhead CPU (UI + supervisor) ≤ 10 % of one core (N/A without the UI), supervisor private bytes ≤ 50 MiB + 4 MiB × sessions, and with `-Baseline <json>` from an earlier `-OutJson` run the UI CPU added ≤ 3 points.
- **First datapoint** (2026-11-22; release build copied out of `target`, scratch `KAAVA_STATE_DIR`, no UI, native bench client; 16 logical cores; Windows 11 26200, inbox conhost). Task 13 records the real comparison with the UI.

  | Run | Echo p50 / p95 / p99 / max (n) | Other |
  |---|---|---|
  | idle, 1 session | 0.20 / 0.28 / 0.34 / 0.92 ms (300) | |
  | flood: 8 claude-like + 1 flood hidden, fast client | 0.09 / 0.17 / 2.49 / 8.18 ms (300) — **gate PASS** | hidden 2.87 MiB/s, 0 resyncs; supervisor 99 % of one core, conhost (flood) 61 %, loadgen 22 % |
  | same, `perf_echo` test | 0.08 / 1.61 / 7.14 / 9.43 ms (300) — PASS | 43 385 frames/s of 77 B |
  | flood, client 10 µs / message | 0.09 / 0.19 / 5.74 / 8.86 ms — PASS | |
  | flood, client 20 µs / message | 0.12 / 0.56 / 4.50 / 8.82 ms — PASS | client 92 % busy |
  | flood, client 30 µs / message | 123 / 236 / 247 / 262 ms — **FAIL** | 0 resyncs: backlog is in socket buffers, under the 8 MiB cap |
  | flood, client 2 MiB/s | 923 / 2661 / 2806 / 2806 ms (60) — **FAIL** | 336 resyncs: claude-like 278, flood 58, visible 0 |
  | agents: 20 sessions (1 visible, 3 claude-like, 8 light, 8 idle) | 0.20 / 0.30 / 0.35 / 0.73 ms | supervisor 0.47 % CPU, WS 17.7 MiB, private 13.0 MiB (budget 130 MiB: PASS) |
  | 20 idle sessions | 0.20 / 0.29 / 0.34 / 16.05 ms (200) | supervisor 0.05 % CPU, WS 22.2 MiB, private 18.8 MiB |
  | supervisor, no sessions, 60 s | | 0.00 % CPU (< 1 tick), WS 8.6 MiB, private 1.9 MiB |

  **After the output-path fix** (2026-11-22, Task 8's last "As built": per-session coalescing, fair overrun, age bound, `focus`). Same machine and method; "before" is HEAD `aac75af` re-run the same evening (its flood ran at ~3.7 MiB/s, faster than the first datapoint's 2.87, which is why its 20 µs row fails here). Supervisor CPU is `perf-sample.ps1 -App kaava` over 15 s of `--hold-secs 20`.

  | Run | Before: echo p50 / p95 / p99 / max | After: echo p50 / p95 / p99 / max | Messages to the client, supervisor CPU, resyncs |
  |---|---|---|---|
  | idle, 1 session | 0.19 / 0.28 / 0.33 / 0.36 ms | 0.23 / 0.32 / 0.37 / 0.48 ms — **idle gate** (p95 ≤ 1 ms) PASS | (0.20–0.23 / 0.28–0.32 across all after-runs) |
  | flood, fast client | 0.07 / 2.56 / 7.41 / 9.24 ms — PASS | 0.10 / 0.20 / 1.49 / 3.56 ms — PASS | flood: 49 512 msgs/s of 78 B → **966 msgs/s of 3.7 KB**; supervisor **96 % → 14 %** of one core; 0 resyncs both |
  | flood, client 20 µs / message | 33 / 45 / 49 / 52 ms — FAIL | 0.09 / 0.17 / 1.56 / 5.56 ms — PASS | client 99 % busy → 4 % |
  | flood, client 30 µs / message | 100 / 246 / 268 / 280 ms — **FAIL** | 0.09 / 0.17 / 0.24 / 6.76 ms — PASS | supervisor 73 % → 16 %; client 99 % → 3 % |
  | flood, client 2 MiB/s | 2613 / 3140 / 3233 / 4259 ms — **FAIL** | 0.13 / 0.20 / 0.22 / 0.49 ms — PASS | resyncs: before 1380 (claude-like 1124, flood 256, visible 0); after 0 (the flood was overrun once during the settle and stays as it was while hidden and flooding); supervisor 37 % → 13 % |
  | flood, client 2 MiB/s + 30 µs / message | — | 0.14 / 0.21 / 0.36 / 0.50 ms — PASS | 0 resyncs |
  | flood, client 2 MiB/s, measured from the flood's start (`--settle-secs 0`) | — | 0.14 / 0.20 / 171 / 330 ms — p99 FAIL | the one transient left: until the age bound (500 ms) overruns the flood, and while what is already in the client's receive buffer (~600 KiB here, not boundable from the server) drains at 2 MiB/s |
  | flood, client 2 MiB/s, **no `focus`** (an older client; 100 samples) | — | 2015 / 2015 / 2016 / 2016 ms — FAIL | 199 resyncs, all flood (fair: 0 claude-like): without knowing what is hidden the server resyncs the flood whenever the queue drains, and each 4 MiB replay is 2 s at 2 MiB/s. The shipped UI sends `focus` |
  | agents: 20 sessions | 0.19 / 0.28 / 0.30 / 0.36 ms | 0.22 / 0.31 / 0.36 / 16.43 ms | 0 resyncs |

  Operating envelope behind a client slower than a hidden flood: echo p95 ≤ 0.25 ms in steady state, with or without per-message cost, as long as the client sends `focus`; a one-off stall of up to ~0.3–0.5 s when a flood first outruns the client. Coalescing window, flood scenario, fast client: 0.5 ms → 1872 msgs/s of 1.9 KB, supervisor 18 %; **1 ms → 966 msgs/s, 14 %**; 2 ms → 491 msgs/s of 7.4 KB, 12 %. The rest is the ~44 000 ConPTY reads/s themselves, so 1 ms was kept. The idle echo is 0.02–0.04 ms higher than before across runs, within the run-to-run noise seen before.

  **After the review fixes** (2026-11-22, Task 8's last "As built", review fixes: the age bound spares the primary session; live output alone is capped and chooses whom to overrun; small held batches are shrunk; control messages are no longer held behind a busy primary). Same method; release binaries copied out of `target`, a scratch `KAAVA_STATE_DIR` per run. "Before" is the supervisor at `f26d8f8` (the output-path fix), "after" the fixed one, both driven by the same new bench and loadgen. Supervisor CPU is `perf-sample.ps1 -App kaava` over 15 s of `--hold-secs 20` (the flood held). New scenario `--scenario switch` (with `--consume-mibps 2`): a hidden session writes an 8 MiB burst, which outruns the client so the tab is overrun, then 384 KiB/s (too much to count as quiet, so it stays overrun while hidden); the client then shows it and watches it for 10 s. Gate: exactly one resync, then live output at no less than half its rate.

  | Run | Before: echo p50 / p95 / p99 / max | After: echo p50 / p95 / p99 / max | Other |
  |---|---|---|---|
  | idle, 1 session (from the `all` run) | 0.20 / 0.28 / 0.30 / 0.57 ms | 0.20 / 0.28 / 0.31 / 0.34 ms — idle gate PASS | idle across all after-runs: p50 0.20–0.21, p95 0.27–0.30 ms |
  | flood, fast client | 0.09 / 0.28 / 5.32 / 7.91 ms — PASS | 0.09 / 0.26 / 4.73 / 7.25 ms — PASS | flood 3.5 MiB/s in 965 msgs/s of 3.8 KB both; supervisor 15.0 % → 17.0 % of one core (run-to-run noise: 13.8–17.0 % across the after-runs' floods); 0 resyncs |
  | agents: 20 sessions | 0.21 / 0.28 / 0.37 / 15.32 ms | 0.20 / 0.28 / 0.34 / 0.52 ms | 0 resyncs |
  | flood, client 30 µs / message | 0.09 / 0.19 / 3.55 / 7.66 ms — PASS | 0.08 / 0.20 / 2.37 / 6.42 ms — PASS | supervisor 15.6 % → 13.8 %; 0 resyncs |
  | flood, client 2 MiB/s | 0.15 / 0.22 / 0.30 / 3.16 ms — PASS | 0.15 / 0.23 / 1.50 / 6.59 ms — PASS | supervisor 11.3 % → 11.9 %; 0 resyncs (the flood is overrun during the settle and stays so while hidden) |
  | **switch**: a busy tab shown after an overrun, client 2 MiB/s | 5 resyncs in 10 s; the last replay (4 MiB) was still being read at 8.9 s, then 0 KiB/s live — **FAIL** | **1 resync**, then live 405 KiB/s for the whole 10 s (it writes 384 KiB/s, plus the console's escapes) — PASS | the resync loop the review found: before, the tab never streamed |

  **Under the bundled OpenConsole 1.25** (2026-11-23, Task 7's last "As built"). Same machine and method (release binaries copied out of the scratch target dir, a scratch `KAAVA_STATE_DIR` per run, `perf-sample.ps1 -App kaava` over 15 s of `--hold-secs 20`), two rounds each. **Before**: the release supervisor of `a26a7d7` (= HEAD `32236c5`'s code), inbox conhost. **New, inbox**: this change's supervisor without the two files beside it (inbox conhost: isolates the cost of the kitty / query scanning). **After**: this change's supervisor with the bundle (OpenConsole). Echo p50 / p95 / p99 in ms, round 1; round 2.

  | Run | Before (inbox) | New, inbox | After (OpenConsole) |
  |---|---|---|---|
  | idle, 1 session | 0.21 / 0.31 / 0.45; 0.23 / 0.46 / 1.03 | 0.20 / 0.29 / 0.34; 0.22 / 0.37 / 0.43 | 0.18 / 0.25 / 0.34; 0.22 / 0.40 / 0.68 — idle gate PASS |
  | flood, fast client | 0.10 / 0.20 / 2.42; 0.13 / 0.33 / 3.95 | 0.09 / 0.25 / 1.91; 0.14 / 0.35 / 3.18 | 0.10 / 0.28 / 0.49; 0.11 / 0.19 / 0.23 — gate PASS |
  | flood, client 2 MiB/s | 0.14 / 0.20 / 0.48; 0.17 / 0.31 / 0.92 | 0.15 / 0.21 / 0.28; 0.19 / 0.31 / 0.43 | 0.15 / 0.23 / 0.37; 0.15 / 0.23 / 0.28 — PASS |
  | agents: 20 sessions | 0.20 / 0.35 / 0.70; 0.20 / 0.34 / 0.60 | 0.19 / 0.29 / 0.41; 0.22 / 0.35 / 0.52 | 0.18 / 0.26 / 0.30; 0.19 / 0.27 / 0.46 |
  | flood held: flood rate, supervisor CPU, console hosts CPU | 3.21 / 3.29 MiB/s; 15.1 / 14.7 %; 59.9 / 60.4 % | 3.79 / 2.60 MiB/s; 15.9 / 17.4 %; 59.0 / 63.6 % | 4.12 / 3.90 MiB/s; 19.3 / 19.6 %; **49.4 / 50.9 %** |
  | flood, client 2 MiB/s: supervisor CPU | 9.8 / 12.0 % | 10.6 / 11.4 % | 16.5 / 14.5 % |
  | session start: `spawn` → PowerShell prompt (median of 8) | 188 ms | | **185 ms** (OpenConsole with its startup DA1 unanswered, i.e. the old supervisor with the bundle beside it: **1198 ms**) |

  Echo latency is unchanged within run-to-run noise, every gate passes, and no run resynced. The supervisor's flood CPU is higher under OpenConsole, by about the extra bytes: the same `kaava-loadgen` flood comes out of OpenConsole as more output (3.9–4.1 MiB/s against 3.2–3.3, frames of ~4.2–4.6 KB against ~3.5 KB: it writes more escapes), and per MiB/s the supervisor costs the same (before 4.5–4.7 % per MiB/s, after 4.7–5.0 %). The kitty / query scanning (new, inbox) costs nothing measurable next to that. The console host itself uses less CPU for the flood (OpenConsole ~50 % of one core against conhost's ~60 %). The overhead-CPU budget (UI + supervisor ≤ 10 % with a flood) was already over before this change (15 %); it is Task 13 ★17's to judge with the UI.

  The echo numbers are unchanged within run-to-run noise (the 2 MiB/s p99 1.50 ms is one run; the 30 µs and fast-client p99s moved the other way), as expected: none of the fixes touches the visible echo's path when nothing is being resynced. What changed is the visible tab's own stream behind a slow client (switch), restores of several full tabs (no replay is overrun any more: `restoring_full_tabs_to_a_slow_client_overruns_no_replay`), control-message latency behind a busy visible tab, and memory: a stalled client's 8 MiB of claude-like redraws used to hold ~40× that in allocations (`a_held_batch_holds_about_as_much_memory_as_it_counts`: 8.26 MB for 210 KB counted), now at most about twice. Memory toward one connection is the live cap plus the replays queued (those asked for, and at most one resync at a time).

  Task 13 (with the UI): `cargo build --release -p kaava-supervisor`, then with the app running, `target\release\kaava-echo-bench.exe --scenario all --hold-secs 40` (sessions it spawns attach to the bench's own connection, not the UI's) while `.\scripts\perf-sample.ps1 -App kaava -Seconds 30` runs during each hold; the UI-side numbers come from Step 4 with tabs opened in the app, and `-OutJson` / `-Baseline` give the 1 → 8 delta.

  The supervisor's private bytes grew across runs in one process (10.4 → 13.0 → 18.8 MiB) although the earlier sessions had been killed: memory the heap kept, worth a look in Phase 1, not a budget problem.
  **Hidden tabs paused** (2026-11-23, Task 8's "hidden tabs are paused"), with the UI, on the user's PC. Release builds of `42b7c56` ("before") and of this change ("after"), each built into a scratch target dir with the app identifier changed for the run only (`--config` with `identifier`, so the single-instance plugin let them run beside the user's Kaava), a scratch `KAAVA_STATE_DIR` and WebView2 user data folder per run. Load as in the WT comparison: sessions 1-8 `kaava-loadgen claude-like` (1 shown), 9 `flood`, spawned in the supervisor before the UI opened (the UI restores them). CPU over 60 s after a 20 s settle, by process tree of the desktop pid (`msedgewebview2.exe --type=renderer` apart) and of the supervisor pid; two rounds each.

  | % of one core | before r1 | before r2 | after r1 | after r2 | WT 1.25 (Task 13) |
  |---|---|---|---|---|---|
  | WebView2 renderer | 32.8 | 32.9 | **1.5** | **1.1** | |
  | other WebView2 + desktop exe | 6.5 | 6.4 | 2.2 | 1.8 | |
  | supervisor | 19.9 | 19.2 | 15.5 | 15.0 | |
  | **Kaava overhead** | **59.2** | **58.5** | **19.2** | **17.9** | **25.9** |
  | workload: console hosts / programs | 50.2 / 30.1 | 49.8 / 28.6 | 50.4 / 29.5 | 50.1 / 30.5 | same |
  | renderer working set | 219 MiB | 211 MiB | 105 MiB | 106 MiB | |

  The supervisor with no client at all, the same load (`ingest`): 14.4-14.7 % at ~61 600 flood lines/s. So it is now nearly all ingest (ConPTY hands it one line per read, ~61 000 reads/s, ~2.3 µs each: the read, the `sessions` lock, the coalescer); not sending the flood to the UI saved ~4-5 points. Tried, not adopted: making the reader wait 0.5/1/2 ms after a read that came right after another (fewer, bigger reads) cut the supervisor to 4.0/3.5/1.6 %, but the flood slowed to 50 500/37 000/22 700 lines/s (and OpenConsole's and the program's CPU with it): ConPTY's pipe holds about 4 KiB, so any wait throttles the app. A bigger pipe would need Kaava to create the pseudoconsole's pipes itself instead of portable-pty (a Phase 1 candidate).

  **Tab-switch latency** (the same after build, real WebView2 over CDP; the `kaava:switch` measure: click → catch-up or replay parsed → next frame drawn). Extra sessions for it: 10 = 4 MiB of flood then quiet, 11 = 4 MiB of claude-like output then quiet.

  | Switch to | Sent | ms |
  |---|---|---|
  | a claude-like tab hidden 1.5-3 s (catch-up) | 1.5-3 KiB | 17-22 |
  | a claude-like tab hidden 10 s / 60 s (catch-up) | 10 KiB / 61 KiB | 19-26 / 24 |
  | a claude-like tab restored hidden, first show (whole replay) | 52 KiB | 25 |
  | a quiet tab with a full 4 MiB scrollback, first show (whole replay) | 4 MiB flood / 4 MiB claude-like | 118 / 94 |
  | the same tab again (catch-up of nothing) | 0 | 15-22 |
  | the tab flooding at 3.7 MiB/s (ring wrapped: whole replay, then live) | 4 MiB | 101, 94, 91 |

  Typical Claude tabs are interactive in ~20-25 ms (one frame plus the round trip). Only a whole 4 MiB replay is near 100 ms; input typed meanwhile is sent at once (it is not held behind the replay). A smaller window for whole replays was not built: the headless VT (next task) replaces them with a screen snapshot. Parse cost alone in a real xterm.js (jsdom, `src/replay.bench.test.ts`, median of 5): claude-like 16 KiB 10 ms, 64 KiB 5 ms, 1 MiB 14 ms, 4 MiB 51 ms; flood 1 MiB 24 ms, 4 MiB 52 ms.

  **Hidden tabs stream while light** (2026-11-23, Task 8's "hidden tabs stream while light"). Same machine, load and method, release builds into a scratch target dir with the identifier changed for the run. "Before" is the build that paused every hidden tab (the "after" above, run again the same afternoon). Overhead = supervisor + all WebView2 + desktop exe, % of one core over 60 s.

  | build | supervisor | WebView2 other | renderer | **overhead** | renderer working set |
  |---|---|---|---|---|---|
  | before (every hidden tab paused), 6 rounds | 13.3-15.5 | 1.4-2.2 | 1.1-1.4 | **15.8-19.1** (17.0, 16.8 in the last pair) | 103-107 MiB |
  | light hidden tabs stream, first build | 15.5 / 13.6 | 2.8 / 2.6 | **6.6 / 6.0** | 24.9 / 22.2 | 132 MiB |
  | + hidden lanes linger 250 ms | 13.5 / 14.1 | 2.2 / 1.9 | 4.5 / 5.1 | 20.2 / 21.1 | 131-135 MiB |
  | + xterm.js patched, no linger | 12.6 / 15.2 | 2.6 / 2.5 | 2.8 / 2.3 | 18.0 / 20.0 | 121-126 MiB |
  | **+ both (as built)** | 14.6 / 14.7 / 15.6 | 1.9 / 2.6 / 1.6 | **1.5 / 2.7 / 1.5** | **18.0 / 20.0 / 18.7** | 111-127 MiB |

  The supervisor's share varies run to run with the flood's rate (it is almost all ingest); the renderer's is what the policy changes. A fourth "as built" round ran a doubled load (18 console hosts in its tree) and is left out. WT 1.25: 25.9 %.

- **Found while measuring: a flood reaches the client as ~44 000 frames/s of ~77 bytes** (ConPTY writes about one line per read; with a client that keeps up nothing queues, so nothing is merged). That costs the supervisor about one full core for 3 MiB/s. A consumer that spends more than ~22 µs per WebSocket message falls behind it: at 30 µs per message the visible echo was p50 123 ms / p95 236 ms (FAIL) with no resync, the backlog sitting in loopback socket buffers. And once a client is slower than the flood in bytes (2 MiB/s), the cap bounds memory but not latency: up to 8 MiB (plus socket buffers) sits ahead of the visible echo, and the overrun falls on whichever session's chunk arrives next, so innocent claude-like sessions are resynced (and their tabs reset) far more often than the flood itself. **Fixed before Task 13**: Task 8's last "As built" (numbers above).

---

### Task 13: Manual parity + survival + speed check (the actual experiment)

**Files:**
- Create: `docs/spikes/2026-11-22-terminal-spike-results.md`

Build a standalone debug exe so the UI can be killed independently of Vite:
```powershell
cd apps/desktop; pnpm tauri build --debug --no-bundle
& "..\..\target\debug\kaava-desktop.exe"
```

Record PASS / FAIL + notes for each (items marked ★ are the gate):

| # | Check | How |
|---|-------|-----|
| ★1 | Truecolor + box drawing | Claude welcome box renders cleanly; colors match Windows Terminal side by side |
| ★2 | Streaming + typing latency | Ask for a long answer; type during streaming — no lag, no dropped keys |
| ★3 | Resize | Drag window narrow ↔ wide during and after output; Claude reflows, no permanent corruption |
| ★4 | Ctrl+C | Nothing selected: interrupts Claude. Twice: exits Claude |
| ★5 | Esc | Interrupts generation |
| ★6 | Permission prompt | Ask Claude to create a file; arrow keys + Enter choose an option |
| ★7 | Copy / paste | Select + Ctrl+C copies; Ctrl+V pastes; multi-line paste shows as a single pasted block |
| 8 | Multi-line input | Shift+Enter / `\`+Enter behaviour vs Windows Terminal |
| 9 | Unicode | Ask Claude to print `✓ ✗ 日本語 🚀 ─│┌┐` — widths align |
| 10 | Shell tab | `+ Shell`: history (↑), tab completion, `Get-ChildItem -Recurse C:\Windows\System32 \| Select -First 5000` while typing in the Claude tab |
| ★11 | Survival | With Claude mid-conversation: `Stop-Process -Name kaava-desktop`; relaunch the exe → tabs reappear with history; Claude responds to a new prompt |
| 12 | Exit | `/exit` in Claude → "[process exited with code 0]"; × closes the tab |
| 13 | Stop | `target\debug\kaava-supervisor.exe stop` → all sessions end; Kaava shows "Disconnected" |
| ★14 | Claude config parity | `/mcp`, `/doctor`, and `/status` in Kaava match the same commands in Windows Terminal (same MCP servers connected, same settings/plugins). Note anything Windows Terminal shows that Kaava lacks because a tool keys off `WT_SESSION` |
| ★15 | Desktop access | In a Kaava shell tab: `start notepad` opens a window. If Claude in Chrome / computer-use tools are configured, one action works from Claude in Kaava exactly as in Windows Terminal |
| ★16 | Fresh environment | With Kaava running: `[Environment]::SetEnvironmentVariable('KAAVA_PROBE','1','User')` in any terminal → open a **new** Kaava tab → `$env:KAAVA_PROBE` prints `1`. Also `$env:TERM_PROGRAM` prints `kaava`, and no `CARGO_*`/`TAURI_*` variables appear in `Get-ChildItem env:` |
| ★17 | Speed budgets | Task 12 numbers meet the proposed budgets (echo p95/p99, overhead CPU, 1→8 hidden delta, supervisor memory); Kaava overhead below VS Code's on the same load |
| ★18 | Feel under load | With 8 Claude-like + 1 flood running in hidden tabs, typing in a real Claude tab feels instant and tab switching is immediate |
| 19 | Rebuild with live sessions | `prepare-supervisor.mjs` no longer stops a supervisor before every `pnpm dev` / `build` (review fix #2 has landed): a no-op build leaves sessions running. Still, don't rebuild the supervisor while sessions matter; when its exe must be replaced it is stopped, after a warning that names the session count |
| 20 | Replay under typing | With ~9 tabs holding MiBs of scrollback, relaunch the UI. Time until the active tab is interactive. During the replay, type ASCII, a dead key (US-International: `'` then `e`) and a Win+. emoji: all arrive, nothing is doubled |
| 21 | Resync | Make a hidden tab flood past 8 MiB (Task 12 load generator). After its resync it shows the current scrollback, with no stray `[?1;2c` or `R` text in any session |
| 22 | Modes after a wrapped reattach | Fill a Claude tab's scrollback past 4 MiB, kill the UI, relaunch, and repeat ★7's multi-line paste; check the cursor is visible and in the right state. Accepted limitation: modes an app set once at startup (`?2004h` bracketed paste, `?25l`, `?1004h` focus reports) are lost after a reattach once the 4 MiB scrollback has wrapped past the sequence that set them (the reset writes `?25h`, so the cursor shows). Phase 1 fixes this with a terminal-state snapshot in the supervisor |
| 23 | Paste paths | Ctrl+V, Ctrl+Shift+V, Shift+Insert and right-click (nothing selected) all paste, filtered; right-click with a selection copies it |
| 24 | WebGL churn | Switch tabs ~30 times quickly: no WebGL warnings in devtools (`KAAVA_DEVTOOLS=1`), no GPU memory growth in Task Manager |
| 25 | Bottom row and resize | The bottom row is fully visible above the status bar. Drag-resize hard while Claude writes output: no lasting corruption, Claude redraws once the drag stops |
| 26 | Single instance | Launch Kaava twice: the second launch focuses the existing window and exits |
| 27 | Supervisor gone | Compare the status line and tabs after `Stop-Process -Name kaava-supervisor` and after `kaava-supervisor.exe stop`; then `+ Shell` starts a new supervisor |
| 28 | Links | Ctrl+click on a URL and on an OSC 8 link opens the default browser; a plain click does not |

ConPTY note for every row (updated 2026-11-23): sessions now run under the **bundled OpenConsole 1.25** (Microsoft.Windows.Console.ConPTY 1.25.261109001, `vendor/conpty/`), the same console host Windows Terminal 1.25 uses, loaded from next to `kaava-supervisor.exe` (`dll_search::load_conpty`; a `conpty.dll` on PATH is never used). So a side-by-side difference with WT is no longer explained by "inbox conhost vs. OpenConsole". Check it: `supervisor.log` says "sessions run under the bundled OpenConsole in …", and in Task Manager / `Get-CimInstance Win32_Process` each session's host is `OpenConsole.exe` from the supervisor's directory, not `conhost.exe` (if the two files are missing, sessions fall back to the inbox conhost, and the log says so). Row 8 changes with it: Shift+Enter in Claude Code is a newline, as in WT (kitty keyboard protocol; Native process parity item 6).

Clean up after ★16: `[Environment]::SetEnvironmentVariable('KAAVA_PROBE',$null,'User')`.

Experiment passes when every ★ row passes. Any FAIL gets a short root-cause note and either a fix task or an explicit deferral to Phase 1.

Commit: `docs: phase 0 terminal spike results`.
