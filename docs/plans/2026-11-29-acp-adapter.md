# One ACP adapter, and phone approvals through Remote Control: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** the roadmap's Part D (the user, 2026-11-29: "ACP … great") and its "Phone approvals" entry ("one tap to Remote Control"). Two pieces:
- **One ACP adapter.**
  - Kaava becomes an Agent Client Protocol client. One adapter starts any ACP agent the user has installed (OpenCode, Gemini CLI, Cursor, Goose, Copilot CLI, Qwen Code, …) and shows it as a **Kaava-drawn conversation tab**: messages, tool calls, plans and permission requests.
  - Its status, Spy, review card, radar and usage come from the protocol's structured events, not from screen signals.
  - Claude and Codex keep their real terminal tabs.
- **Phone approvals, the Claude path.** The phone's "Needs you" push names the session and the tool, and the app shows the command. One tap opens that session in Claude's own Remote Control, where its dialog is waiting. Kaava types nothing and answers nothing.

The documents this builds on:
- `docs/research/2026-11-29-acp.md` (**ACP**, written with this plan): the protocol, the agents and their Windows starts, T3 Code's client, the fit with Kaava's rules (§4), the seam mapping (§5), the Claude path (§6).
- `docs/plans/2026-11-27-agent-adapters-and-profiles.md` ("the adapters plan"):
  - the `Adapter` trait and `Caps` (§2.2, Part A as built);
  - AP4 (every surface asks a capability), AP5–AP7 (launch profiles), AP12 (no isolation without the CLI's own flag), AP13 (no provider network calls), AP14 (old clients);
  - `parity_agents.rs`, P1–P12.
- `docs/plans/2026-11-27-phone-companion.md` ("the companion plan"):
  - CP1–CP3 (read-mostly, confirmed taps), CP12 (the live view shows what the PC shows), CP13 (the Remote Control link);
  - §2.6 (the five actions, `based_on`), §2.8 and Task 10 as built (Web Push, Minimal only), the bridge's allow-list (`bridge::rule`), H-P1.
- `docs/plans/2026-11-27-review-cards-timeline.md` §B2: the content levels, and "never sent at any level: … commands".
- `docs/plans/2026-11-26-master-controller.md`: MC2 (Kaava sends only text the user saw), MC3 (held while Working), MC5 (receipts).
- `docs/plans/2026-11-26-agent-spy-status-bar.md`: `ToolNow`, D4 (a command's first line, 80 characters, memory only).
- `docs/plans/2026-11-25-phase1-persistence-recovery.md`: D10 (never "the last one"), D11 (only ids, offsets and sealed briefs stored).
- `docs/design/DESIGN.md` §7 (honest status), §2 (role glyphs, no provider logos).
- The user's notes: Claude first, Windows first; speed and native parity are gates; estimates in agent hours; the plugin-cost warning before a real-Claude test.

**The hard rules** (the user's; nothing here relaxes them):
- **Kaava never answers a permission request or a question for the user.** The only answer is the user's own click (or, if question 3 says so, a confirmed phone tap) on one of the agent's own options. There is no auto-approve mode, no policy, no timeout and no "remember for Kaava". The spec's one required answer, `cancelled` for an open request after `session/cancel`, is sent only after the user's Stop or the user's close of the tab.
- **Kaava provides no file system and no terminals to an ACP agent** (`fs` and `terminal` off). The agent reads, writes and runs with its own tools in its own process, as it does in a terminal. So Kaava writes no file for an agent and runs no command for it, mutating git included.
- **Kaava never changes an agent's config.** `mcpServers: []`, no `systemPrompt`, no behaviour `_meta`. A mode change (`session/set_mode`) happens only on the user's click, and one that asks less gets a sheet first.
- **The agent starts exactly as the user's action names it:** its exe, plus its ACP arguments from one module (`acp/launch.rs`), plus the tab's launch profile. Nothing else.
- **Claude and Codex are not offered over ACP.** `claude-agent-acp` and `codex-acp` would replace the real TUI and the user's own `claude` with an adapter's (ACP §2, §4).
- **Kaava installs nothing and fetches no registry.** It starts what is on the user's PATH, or the exe the user picked.
- **Kaava never types into a terminal tab, never turns Remote Control on, and keeps the companion's rules** (never through the user's subscription; no Remote Control traffic through Kaava).

---

## 1. Decisions (provisional; each is a question at the end)

- **AX1. ACP v1 only, for now.** Kaava's `initialize` asks for `protocolVersion: 1`, and v2 waits until it leaves Preview (ACP §1.1). A v2 answer is refused, named in the tab: "This agent speaks ACP 2 only."
- **AX2. One adapter, many agents.**
  - `agents::acp::Acp` implements the seam's `Adapter` once.
  - A **built-in table** (`acp/known.rs`) names the agents Kaava knows, with each one's id, label, exe names, Windows resolve rule and ACP arguments (OpenCode `acp`, Gemini `--acp`, Cursor `acp`, Goose `acp`, Copilot `--acp`, Qwen `--acp`, Kimi `acp`). It is pinned from the registry at plan time (ACP §2), and `installed` comes from a file check, as `FEATURE_AGENTS` does today.
  - A **custom ACP command** (an exe the user picks and literal arguments, no shell) is the escape hatch (question 6).
- **AX3. Capabilities Kaava advertises:** `fs: { readTextFile: false, writeTextFile: false }`, `terminal: false`, `auth: { terminal: false }`. No `elicitation`, `plan`, `subagents`, `session.notices` or `session.compaction` in the first cut. Each is a later opt-in once its view exists (§9).
- **AX4. Permission requests are a Kaava in-page dialog in the ACP tab.**
  - The dialog shows the tool call as the spec asks: kind, the full command (`rawInput`) or the paths and diff, the agent's `title` marked as the agent's words, and "outside this project" for a path outside the session's `cwd` (T3's containment check).
  - Each of the agent's options is a button, labelled with its `name`, ordered by `kind`.
  - The answer is the clicked `optionId`, sent once. A second click is ignored, and a request the agent withdrew (by cancel or exit) is refused as stale.
  - The tab says **Needs you** while any request is open.
- **AX5. Status from the protocol (DESIGN §7, exact).**
  - **Working:** a `session/prompt` is outstanding.
  - **Needs you:** a `session/request_permission` is outstanding.
  - **Idle:** neither.
  - **Done:** an `end_turn` answer after Working.
  - **Stopped:** a `cancelled` answer.
  - **Failed:** a `refusal` or a `max_*` answer, an error answer, or an exit not 0.

  No settle time is needed: these are messages, not modes.
- **AX6. Pipes, not ConPTY.** The supervisor starts the agent with three pipes, `CREATE_NO_WINDOW`, in its job object, with the tab's environment (profile included). stdout is read line by line, with a cap of 8 MiB a line (a longer line fails the session, named). stderr goes to a 64 KiB in-memory ring, shown in the tab only when the agent fails, and passed through the redactor (AP11). Nothing from either is written to disk.
- **AX7. The conversation lives in the supervisor's memory, and on disk only as an id.**
  - An ACP session keeps its normalized events in a ring of **4 MiB** per session. A client (re)attaching gets them from a sequence number.
  - `state.db` keeps only `{ agent, session id, cwd, profile, started, ended }`.
  - After a relaunch the tab comes back ended. **Resume** sends `session/load` (replay) if the agent has `loadSession`, else `session/resume`, by id, on a click. **Choose conversation…** shows `session/list` for the tab's folder.
  - Nothing of the conversation is sealed or stored (D11).
- **AX8. Prompts are the user's text only** (MC2).
  - The ACP tab's composer sends `session/prompt` with one text block. The composer plan's checked messages reach ACP tabs through the same check.
  - A prompt sent while Working is **held** until the turn ends (MC3), because v1 agents may refuse a second one (OpenCode does, ACP §2).
  - **Stop** is `session/cancel`, then `cancelled` for any open request.
- **AX9. Agent text is untrusted** (ACP §1.5).
  - The view renders Markdown without raw HTML, as text nodes only, and fetches no images.
  - Links open only on a click, with the full target shown. Bidi, zero-width and tag characters are shown as visible marks in commands, paths, URLs, diffs and permission requests.
  - Kaava names the agent from its own table, never from `agentInfo`.
- **AX10. The phone and ACP sessions.** The phone's workspace lists ACP sessions with their states, the pending permission's tool and command (CP12), and Peek as the conversation's last lines. Whether the phone can **answer** a pending permission is question 3. Recommended: yes, `allow_once` and `reject_once` only, as a sixth confirmed action behind its own setting, off by default.
- **AX11. Phone approvals for Claude: a push that names the tool, and a tap that opens Remote Control.**
  - At the trigger feed's Needs you (settled 60 s), the supervisor adds what the Spy already knows: the tool's name and the waiting kind ("permission", "question", "dialog", from the pid file's `waitingFor`).
  - The lock-screen words are "App · S03 needs you · Bash" (question 9). The command's first line (D4) is shown only inside the app, over the encrypted channel.
  - The payload also carries the session's sealed Remote Control link when it matches CP13, as a field that is never shown (question 10).
  - The service worker's tap opens the link. Where the platform won't open it from a tap, the tap opens the PWA at that session, with **Open in Claude** first.
- **AX12. Nothing new for Claude-only users.** No ACP code runs, no thread exists and no bundle byte loads until an ACP agent is started (gate AA1).

## 2. Design

### 2.1 The pieces

```
supervisor
  agents/acp/
    mod.rs        Acp: the Adapter impl (caps, resolve, phase from the session's state, resume by id)
    known.rs      the built-in table (id, label, exe names, npm entry rule, ACP args); the custom command
    launch.rs     the ONLY builder of ACP arguments (parity_agents row)
    rpc.rs        newline JSON-RPC 2.0 over pipes: ids, requests both ways, notifications, -32601 for
                  anything not advertised, $/cancel_request answered, line cap, no batches sent
    client.rs     initialize, session/new|load|resume|list|close, prompt, cancel, set_mode, authenticate
    session.rs    one ACP session: its process, its state machine (AX5), its event ring (AX7)
    events.rs     session/update → Kaava's AcpEvent and the neutral agents::record::Event
    answer.rs     permission requests: open, answered (once), withdrawn; the ONLY sender of an outcome
  phone_push.rs   + tool / kind / link in the Needs-you payload (§2.7)
desktop
  ui/acp/         (lazy chunk) AcpTab: conversation, tool cards, permission dialog, composer, mode menu
  state/agents.ts ACP agents in the New menu (from `agents`), caps
apps/phone
  session view    ACP sessions; the Claude Needs-you card; (question 3) the ACP answer sheet
  sw.js           notificationclick → the Remote Control link, else the session
```

### 2.2 The adapter in the seam

| `Adapter` / `Caps` | ACP |
|---|---|
| `id`, `label` | `acp:<known id>` ("acp:opencode", "OpenCode"); a custom command is `acp:custom:<n>` with the user's name |
| `resolve` | the exe from PATH or the user's pick. An npm shim (`gemini.cmd`, `copilot.cmd`, `qwen.cmd`) resolves to `node <entry.js>` as Codex's does, its entry per package from the recording. A `.cmd` that wraps nothing Kaava can find (Cursor's, if so) runs through `cmd.exe /d /c` with the standard library's batch escaping, fixed arguments only. `KAAVA_ACP_<ID>_PATH` overrides in tests. |
| `phase` | from the ACP session's state (AX5), never from a screen |
| `linker` | `None`: `session/new` returns the id |
| `records` | live: `events.rs` produces `ToolUse`, `ToolResult`, `FileEdit`, `Prompt`, `Usage` |
| `resume_args` | `None`: resume is a protocol call, not argv. The tab's **Resume** goes through `client.rs` with the id, never "latest" (there is none in ACP). |
| `isolate_args` | `None` (AP12) |
| `caps` | `link: true` (exact), `transcript: true` (live events), `children: false`, `edits: true`, `shell_calls: true`, `resume: loadSession \|\| resume`, `fork: false`, `isolate: false`, `composer: true`, `usage: Context` (+ cost when sent), `lead: "work through the tasks in order and keep the plan current"` |

The Spy's model, the radar's index, the review's Checks and the usage meter already take neutral events (adapters plan, A2 and C3). The ACP session feeds them directly, with no tailer.

### 2.3 The user flow

```
New tab ▾
  Claude Code
  Codex CLI
  ── ACP agents ──
  OpenCode                       (found: C:\…\opencode.exe)
  Gemini CLI                     (found: npm)
  Cursor                         not installed
  Custom ACP command…
```

1. **Start.** The user picks OpenCode. The supervisor starts `opencode.exe acp` in the project folder, with the tab's profile. It sends `initialize` (v1, AX3's capabilities), then `session/new { cwd, mcpServers: [] }`. The tab shows "OpenCode · ready" and the agent's modes and models, if it lists them.
2. **Sign-in.** If `session/new` answers `auth_required`, the tab lists the agent's `authMethods`.
   - An agent-handled method is a button that calls `authenticate`.
   - Otherwise the tab says what the agent's docs say ("Sign in in a terminal: `opencode auth login`") with **Copy** and **Open a terminal here** (a shell tab in that folder; Kaava types nothing into it).
3. **A turn.** The user types in the tab's composer and sends. The tab shows the agent's messages as they stream, each tool call as a card (kind, title, status, command or paths, diff), and the plan as a checklist. The rail says Working; the Spy card says the current tool.
4. **A permission.** The agent asks:

   ```
   ┌ OpenCode wants to run a command ───────────────────────────────┐
   │ pnpm test --filter api                                         │
   │ in C:\…\app            (the agent's title: "Run the API tests") │
   │                                                                │
   │ [Allow once]   [Always allow pnpm test (OpenCode remembers)]   │
   │ [Reject]                                                       │
   └────────────────────────────────────────────────────────────────┘
   ```

   The rail says Needs you, and the trigger feed counts it (the phone, ntfy and the webhook, as for Claude). The user clicks, and the agent goes on.
5. **Stop.** Stop (or Esc in the tab) sends `session/cancel`. Any open request is answered `cancelled`, and the tab says "Stopped".
6. **Done.** `end_turn` makes it Done. The review card has Asked (the prompt), Changes (git), Checks (`execute` calls and their status) and Risks (the radar's).
7. **Relaunch.** The tab comes back ended, with **Resume**, which replays the conversation through `session/load`.

### 2.4 Answering, exactly

- `answer.rs` is the **only** code that sends a `session/request_permission` result. A source test holds it to that: no other file builds `"outcome"`.
- It sends `selected` only for an `AcpAnswer { request_id, option_id }` from a client:
  - the request must still be open, and the option one of that request's own;
  - a desktop connection, or the bridge's role only if question 3 allows it, and then only `allow_once` / `reject_once` kinds;
  - at most once per request.
- It sends `cancelled` only from **Stop**, a tab close the user confirmed ("OpenCode is asking for permission. Closing cancels it."), or Kaava's own shutdown. The last one is the spec's "internal cancellation", and the tab says so on the next launch.
- **No timer exists in `answer.rs`.** A request stays open until it is answered or the agent goes (gate AA4).
- `session/set_mode` goes only from a click on the tab's mode menu. A mode whose id or name says it asks less (`auto`, `auto-approve`, `yolo`, `full`, `bypass`, by a small list, or any mode the user hasn't picked before) gets a sheet: "Gemini CLI's 'auto-approve' mode: Gemini will run tools without asking you. Kaava won't ask either." Kaava never picks a mode at start.

### 2.5 The protocol subset Kaava speaks

| Method | Kaava | Note |
|---|---|---|
| `initialize` | sends, v1 | `clientInfo { name: "kaava", version }` |
| `authenticate` | sends, on a click | agent-handled methods only |
| `session/new`, `session/load`, `session/resume`, `session/list`, `session/close` | sends | the last four only when advertised |
| `session/prompt`, `session/cancel` | sends | one text block; held while Working |
| `session/set_mode` | sends, on a click | |
| `session/update` | handles | the variants AX3 allows; unknown ones counted and ignored |
| `session/request_permission` | handles | §2.4 |
| `fs/*`, `terminal/*`, `elicitation/create` | **refused** `-32601` | not advertised, so a compliant agent never calls them; a test calls them anyway |
| `$/cancel_request` | handled | answers the named request `-32800` if Kaava is still holding it |

### 2.6 Persistence and privacy

- **Stored:** `acp_sessions(id, agent, conv_id, cwd, profile_id, started, ended)` (a migration). No message, tool call, command or path.
- **In memory only:** the event ring (AX7), the stderr ring (AX6), and the pending requests.
- **Logs:** the supervisor log names methods and sizes, never params (the message filter gains `acp_*`).
- **Redaction:** AP11's redactor runs over the stderr ring and over any error text shown.

### 2.7 Phone approvals (the Claude path)

From ACP §6. Every piece is built except the payload's three fields and the worker's tap.

- **The trigger:** the feed's Needs you, settled 60 s (§B2.4), for a Claude tab.
- **The words:** `levels::message` gains one Minimal-safe part, the **tool name** from the Spy's `ToolNow.name` ("Bash", "Edit", "WebFetch"; a name capped at 24 characters, ASCII letters, digits, `_` and `:` only, else left out). It also gains the waiting kind from `ToolNow.waiting`: "permission prompt" makes "needs you · Bash"; "input needed" makes "has a question"; other kinds make "needs you". The result is "App · S03 needs you · Bash". The rule is the same in `words.rs` and `osNotify.ts`, with one golden test.
- **The command** (first line, 80 characters, D4) is **not** in the push by default. The PWA's session view shows it over the channel: "Waiting: permission · Bash · `pnpm test --filter api`". It comes from the `spy` message the phone already reads.
- **The link:** `PushPayload` gains `link?`, only when the session's sealed `remote_link` matches `remote_link_matches` at send time. It is encrypted with the rest (RFC 8291), never shown, and checked again by the worker before use. A session with no link sends none.
- **The tap** (`sw.js` `notificationclick`):
  - With a `link` that passes the same check, it calls `clients.openWindow(link)`.
  - If that throws, or the platform is one the hands-on round marks as not handing off, it opens `./#session=<n>&open=claude`.
  - The PWA then shows that session with **Open in Claude** first and focused: one more tap, the platform's limit.
- **Remote Control off for that session:** no link, so the tap opens the session, which says "Remote Control isn't on for this session. Turn it on in Claude (`/remote-control`) on the PC." (CP13's words.)
- **Answered at the PC first:** the next state clears the card. The link still opens the conversation, which is harmless.
- **Claude's own push** ("Push when actions required") may come too. Question 11 asks whether to skip Kaava's for a session with a link.

## 3. Gates (AA1–AA12, PA1–PA4)

Measured in Task X0 (main at this plan's branch point) and again in Task X10, with the existing harness: medians of 4 rounds, bins alternated.

| # | Gate | Budget | How |
|---|---|---|---|
| AA1 | **No cost for Claude-only users.** The `spy`, `signals` and `idle` cases, no ACP agent started | supervisor and UI CPU within **+0.05** points; private bytes **+≤ 128 KiB**; idle wakeups unchanged; **0** ACP threads, pipes or timers; main bundle **+≤ 0.6 KB** gzip JS, **+≤ 0.1 KB** CSS; the ACP tab a lazy chunk **≤ 14 KB** gzip | `ui-perf.ps1`; a thread and handle counter; `vite build` |
| AA2 | **Idle costs nothing.** 8 fake ACP agents at Idle, 60 s | supervisor **0** wakeups beyond the pipes' blocked reads; **0** timers armed; **0** bytes to any client | `idlewake`; counters |
| AA3 | **Working cost.** One fake agent streaming 200 updates a second for 30 s, its tab shown | supervisor CPU **≤ 1.5** points; UI main thread **≤ 8 %**; ≤ **10** messages a second to the desktop (coalesced per frame); the ring capped at 4 MiB | `ui-perf.ps1 -Case acpstream` (new) |
| AA4 | **Never answered for the user.** A fake agent asks 50 permissions across every path: no client, a desktop that closes, a relaunch, a phone (both settings), a 10-minute wait, a mode change | **0** `selected` outcomes not from an `AcpAnswer`; **0** outcomes of any kind without a user act, apart from shutdown's `cancelled`; a request open for 10 minutes still open; every `allow_always` from a click on that option | `acp_answer.rs` (the fake records every outcome); a source test: `"outcome"` built only in `answer.rs` |
| AA5 | **No client capabilities.** Every fake agent's `initialize` | `fs` and `terminal` false or absent; an agent calling `fs/write_text_file` or `terminal/create` anyway gets `-32601`; **0** files written and **0** processes started by Kaava for it | `acp_caps.rs` with a file-tree and process counter |
| AA6 | **Parity of the start.** Each known agent and a custom command | argv exactly `[exe, …the table's args]` (or `[node, entry, …args]`); environment exactly the user's plus the profile's diff; ACP arguments built only in `acp/launch.rs` | `parity_agents.rs` row; `acp_spawn.rs` with the fake printing its argv and env names |
| AA7 | **Phase exactness.** The fake's scripted turns: end_turn, cancel during a permission, refusal, an error answer, exit 1 mid-turn, a held second prompt | the rail's state equals the script at every step, **100 %**, ≤ **50 ms** after the message | `acp_phase.rs`; `agents.test.ts` over the same fixture |
| AA8 | **Latency.** An update written by the fake → the tab drawn | p95 **≤ 100 ms**; a permission request → the dialog shown **≤ 150 ms**; a click → the outcome on the agent's stdin **≤ 50 ms** | e2e with the fake |
| AA9 | **Privacy.** Markers in a prompt, a message, a command, a path and stderr | **0** occurrences in `state.db`, its WAL, `supervisor.log`, any snapshot or frame; only ids, the folder and the profile id stored | `state_privacy.rs` extended |
| AA10 | **Untrusted text.** Fixtures with raw HTML, `<img src=http…>`, a `javascript:` link, bidi and zero-width characters in a command, ANSI in a message | nothing executed or fetched (a request counter); every hidden character shown; the link's target shown and opened only on a click | `ui/acp` tests; Playwright with a request log |
| AA11 | **Old clients.** A v1 client and the current desktop built without `acp` | no ACP session in `sessions`; every message still parses; an old desktop sees nothing new | the v1-client test extended |
| AA12 | **Robustness.** A torn line, an 8 MiB + 1 line, invalid JSON, an unknown update variant, an unknown method, a response to an unknown id, the agent's exit with requests open, stdout garbage before `initialize` | the session fails named ("OpenCode wrote something that isn't ACP") or ignores the update and counts it; never a panic; no request left open on the PC side | `acp_rpc.rs` |
| PA1 | **Push words.** The Needs-you fixtures (permission, question, dialog; a hostile tool name) | the words equal the golden ones in Rust and TS; a tool name breaking the character rule is left out; **0** commands, paths, titles or prompts in any push payload at Minimal | `words.rs` and `osNotify.test.ts` goldens; Task 10's marker test extended |
| PA2 | **The link.** Each of `bridge.rs`'s good and bad link fixtures as the sealed link | the payload carries `link` only for a good one; the worker opens only a good one; a bad one opens the session view | `phone_push_e2e.rs`; `swPush.test.ts` |
| PA3 | **One tap.** Headless Chromium: a delivered Needs-you push with a link | one `notificationclick` → one navigation to the link, no other window (where the platform hands off, per H-PA1) | `apps/phone/e2e/push_sw.py` extended |
| PA4 | **No new egress.** Phone on, approvals pushes sent | connections only to the push-service allow-list (N1, PH10) | the socket counter |

---

## 4. Protocol (additive; behind `welcome.features`)

**`FEATURE_ACP = "acp"`** (Tasks X5, X6):
- `ServerMsg::Agents` rows gain `kind: terminal | acp` and, for ACP, `found: path | npm | none`. ACP sessions are never in `sessions` (AA11). They have their own list:
  - `ClientMsg::AcpSessions` → `ServerMsg::AcpSessions { list: [AcpInfo] }`;
  - `AcpInfo { id, agent, label, cwd, profile?, state, conv_id?, modes?, current_mode?, ended? }`.
- `ClientMsg::AcpStart { agent, cwd, profile? }` → `AcpInfo`, or `acp_refused { reason: not_installed | version | auth_required | failed, detail? }`.
- `ClientMsg::AcpWatch { id, from_seq }` → `ServerMsg::AcpEvents { id, seq, events: [AcpEvent], truncated_before? }`. Coalesced per 100 ms while streaming.
  - `AcpEvent` is one of: `message { role: agent | user, message_id?, text }`, `tool { tool_call_id, kind, title, status, command?, paths?, diff? }`, `plan { entries }`, `permission { request_id, tool_call_id, options: [{ option_id, name, kind }] }`, `permission_closed { request_id, outcome }`, `turn { state, stop_reason? }`, `usage { used, size, cost? }`, `mode { current }`, `stderr { text }` (only on failure).
- `ClientMsg::AcpPrompt { id, text }` → `receipt` (held, sent, refused); `AcpCancel { id }`; `AcpSetMode { id, mode_id }`; `AcpAuthenticate { id, method_id }`.
- `ClientMsg::AcpAnswer { id, request_id, option_id }` → `ServerMsg::AcpAnswered { id, request_id }`, or `AcpAnswerRefused { id, request_id, reason: stale | unknown_option | not_allowed }`.
- `ClientMsg::AcpResume { row }` (from `acp_sessions`) and `AcpList { agent, cwd }` → `AcpConversations { list: [{ conv_id, title?, updated? }] }`.

**The bridge's role** (`bridge::rule`): `AcpSessions` and `AcpWatch` are reads. `AcpAnswer` is an act only if question 3 says yes, behind `phone_acp_answer` (off by default), and only for options of kind `allow_once` and `reject_once`, with `based_on` the request id. Everything else ACP is refused. The exhaustive variant test (PH8) gains the new variants.

**Phone push** (inside `FEATURE_PHONE_PUSH`): `PushPayload` gains `tool?` (in the words only), `link?` (never shown), and `kind?: permission | question | dialog`. The phone's strict parser accepts the three fields and nothing else.

Every message gets fixtures, contract tests both ways, and the v1-client test.

---

## 5. Conventions

As the adapters plan (§5): scratch state (`KAAVA_TEST=1`), `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-acp-target"` (deleted after the lane: lane disk hygiene), tests that fail first and are mutation-checked.
- **A fake ACP agent** (`tests/helpers/fake_acp.rs`) plays scripts from fixtures: it streams updates, asks permissions, records every outcome and every client call, prints its argv and environment names, and can misbehave (AA12).
- **No real agent** except the recording H-A1, with the user's OK. No real Claude except H-PA1, which is the companion plan's H-P1, with the plugin cost stated first.

---

## 6. Tasks

#### Task X0: Baseline
**Built:** AA1's baseline (the `spy`, `signals`, `idle` cases; private bytes; thread and handle counts; the bundle). **0.5 h** (+ ~1 h wall clock of measuring, serialized with other plans).

#### Task X1: The JSON-RPC client over pipes, and the fake agent
**Files:** `agents/acp/rpc.rs`, `tests/helpers/fake_acp.rs`, `tests/acp_rpc.rs`.
**Tests:**
- AA12's cases;
- requests both ways with interleaved ids;
- a notification never answered;
- `-32601` for `fs/*`, `terminal/*`, `elicitation/create` and an unknown method;
- `$/cancel_request`;
- the line cap;
- the stdout reader's thread gone with the process.

**Mutants:** an answer sent for a notification; a request id reused; the cap off. **2 h.**

#### Task X2: The adapter, the known table, launch and resolve
**Files:** `agents/acp/mod.rs`, `known.rs`, `launch.rs`, `client.rs` (initialize, new, close); `programs.rs` (a pipes spawn beside ConPTY's, in the job, `CREATE_NO_WINDOW`); `parity_agents.rs` (the ACP row).
**Tests:**
- AA6;
- AX1's refusal of a v2 answer;
- `auth_required` named;
- an npm shim resolved to `node` + entry (fixture trees for Gemini, Copilot, Qwen);
- the custom command's literal arguments (no shell);
- AA5.

**Mutants:** an ACP argument built outside `launch.rs`; `fs` advertised true; `mcpServers` not empty. **2 h.**

#### Task X3: The session: state, events, the ring, the seam's surfaces
**Files:** `agents/acp/session.rs`, `events.rs`; the Spy, radar, review and usage taking the ACP session's neutral events; `timeline` (an ACP tab takes turn and Needs-you frames as text summaries, no screen).
**Tests:**
- AA7 and AA2;
- `execute` → Checks;
- `edit` locations and diff paths → `FileEdit`s (absolute, Windows case);
- `usage_update` → the meter labelled "from OpenCode";
- the ring's cap and `truncated_before`;
- unknown variants counted.

**Mutants:** Done on `cancelled`; a path made relative; the ring uncapped. **2 h.**

#### Task X4: Answers, Stop and modes
**Files:** `agents/acp/answer.rs`; `client.rs` (prompt, cancel, set_mode, authenticate); the held prompt (MC3's queue for ACP tabs).
**Tests:**
- AA4 (every path, including 10 minutes open);
- a second click ignored;
- a withdrawn request refused as stale;
- Stop answers every open request `cancelled` and nothing else;
- set_mode only from `AcpSetMode`;
- the source test (`"outcome"` only in `answer.rs`).

**Mutants:** a timer that answers; `selected` on close; an option id not the request's accepted. **1.5 h.**

#### Task X5: The messages, persistence and resume
**Files:** `kaava-ipc` (`FEATURE_ACP`, §4, fixtures), `server.rs`, `state/db.rs` (`acp_sessions`, a migration), `client.rs` (load, resume, list).
**Tests:**
- AA9 and AA11;
- Resume uses `session/load` when advertised, else `session/resume`, else isn't offered;
- Choose conversation… lists only the tab's folder;
- contract tests both ways.

**1.5 h.**

*As built (lane ACP-S, 2026-11-29), X0-X5:*
- **X0:** the baseline is the test suite on main `e292a06` (1,922 passed, 0 failed, 27 ignored). AA1's CPU, private-bytes and bundle numbers need the app (`ui-perf.ps1`) and wait for X10's measuring window.
- **The client is Kaava's own, with hand-written types** for §2.5's subset. The schema crate was not in the cargo cache, so nothing was downloaded.
- **Modules:** `agents/acp/` holds `rpc`, `client`, `known`, `launch`, `process`, `session`, `events`, `answer` and `hub`.
  - The ACP adapter is not in `agents::ADAPTERS`, so `spawn_agent` never starts one.
  - `parity_agents.rs` holds the ACP arguments to `launch.rs`.
  - `acp_session.rs` holds the outcome to `answer.rs` and keeps timers out of it.
- **Resolve:**
  - `KAAVA_ACP_<KEY>_PATH` (an `.exe`) comes first.
  - Then `<exe>.exe` on PATH.
  - Then npm's `<exe>.cmd`, seen through to `node <entry>`. The entry is read from the shim's own line, else the package's `bin`, and only inside that package.
  - A `.cmd` with no package (Cursor's, if so) is "not installed"; the custom command is the way.
  - The custom command follows the shell profiles' rules, and also refuses Codex and the ACP adapters of Claude and Codex.
- **Wire changes from §4:**
  - `acp_start` takes an optional `command` and `label` (the custom command).
  - `acp_prompt` carries the client's `prompt_id` for its receipts.
  - `acp_set_mode` takes `confirmed`. A mode whose words ask less, or one not picked yet in this session, is refused `confirm` without it, and `AcpMode.asks_less` says which.
  - `acp_close` and `acp_unwatch` were added.
  - `acp_sessions` also lists the ended rows, and subscribes the connection to `acp_session` at each change.
  - `auth_required` is a state (`sign_in`, with `auth_methods`), not a refusal.
  - Refusals of acts are `acp_act_refused { op, reason }`.
- **ACP agents in `agents`:** sent only to a client that sent `client_features` with `acp`. That message replaces the earlier one, so a desktop sends every word it reads in one.
- **Surfaces fed:**
  - The collision radar gets edit calls' paths (`Touched`, by the ACP session's id, from the tabs' own counter).
  - The checks book gets `execute` calls classified as build or test runs.
  - Usage is an `AcpEvent::Usage` only: the usage hub isn't fed.
  - The Spy's `ToolNow`, the timeline's frames and the trigger feed's Needs you are not fed yet: left for X10, or for the phone lane's X8.
- **Persistence:** migration 0026 adds `acp_sessions`, which keeps only ids, label, folder, profile, resume form and times. Clear all deletes it.
- **Shutdown:** Kaava sends `cancelled` for each open request, closes stdin, allows 0.5 s, then kills the job.

#### Task X6: The ACP tab in the desktop (lazy chunk)
**Files:** `apps/desktop/src/ui/acp/` (AcpTab, the message renderer, ToolCard, PermissionDialog, Composer, ModeMenu), `state/agents.ts` (ACP agents in the New menu from `agents`), `protocol.ts`.
- The renderer is Kaava's own: paragraphs, emphasis, inline and fenced code, lists, links as text with the target shown, and no HTML. No new package.
- The permission dialog follows §2.3's sketch: options as buttons, the full command or diff, "outside this project", the agent's title marked as the agent's words.
- It takes focus only when this tab is shown, and never covers another tab's Needs you (the Spy plan's rule).

**Tests:** AA10, AA8's UI half, AA1's chunk and main-bundle budgets; keyboard: Enter sends; in the dialog, each option is a button with no default. **3 h.**

*As built (lane ACP-D, 2026-11-29):*
- **Where:** `apps/desktop/src/ui/acp/`. `lazy.ts` is all the main bundle holds: `FEATURE_ACP`, the link main.ts fills, `takeAcp` (every `acp_*` message), and `AcpPart`. The `AcpUi` chunk (`AcpUi.tsx`, `model.ts`, `text.tsx`, `acp.css`) imports neither the signals nor `protocol.ts`; k7.test.ts holds that.
- **When it loads:** the first time the supervisor tells of an ACP session (live, or ended and kept), or when the user opens **New ACP session…**. An empty `acp_sessions` loads nothing, so a Claude-only user never loads it.
- **`client_features`:** one message naming every word the desktop reads, now `["cos_changes", "acp"]` (`protocol.ts` `CLIENT_READS`). It is still sent once per welcome, before the watches. `acp_sessions` is asked at each welcome with `acp`.
- **The tab:** ACP tabs sit in the tab row after the terminals' (`#acp-tabs`). The conversation is drawn over the stage (`#acp`). A terminal coming on screen (`activate`) hides it. The rail lists the project's ACP sessions and the ended rows kept, with **Resume** by row. The status bar adds " · N ACP (n needs you)".
- **The conversation:**
  - Messages append by role and `message_id`. A `tool` replaces its card by `tool_call_id`.
  - The plan is a checklist. Usage is labelled "from <agent>".
  - Notes cover Stopped, a failed turn, stderr and the end.
- **The permission card:**
  - The card is pinned above the composer while the request is open.
  - It shows the full command or input, the paths with "outside this project", the diffs, and the agent's title marked as its words.
  - Its buttons are the request's options, in kind order, labelled with their names. No button is the default: the card takes focus (unless the user is typing), never a button.
  - Only a click answers, once (`model.ts` `answer`). A stale refusal removes the buttons.
  - An answer the supervisor hadn't acknowledged when the connection dropped can be clicked again after the reconnect. The supervisor still sends at most one.
- **Stop, Close, modes, sign-in:**
  - **Stop** (and Esc in the tab while a turn runs) sends `acp_cancel`.
  - **Close** (the tab's × or the header's) asks in the page while a request is open.
  - **A mode** with `asks_less` gets the sheet first, then `confirmed: true`. A `confirm` refusal also opens the sheet. Its words say "will run tools without asking you" only when the mode's own words say it asks less.
  - **Sign-in** shows the agent's methods as buttons, plus **Open a terminal here** (a shell tab; Kaava types nothing).
- **Prompts:** the composer's Enter sends (Shift+Enter is a new line). The receipts show sending, held and refused (with its reason).
- **Choose conversation…:** shown when `info.list` is set. It lists `acp_conversations`, and offers **Resume** only for a conversation whose row Kaava kept. The wire has no resume by `conv_id`, so another conversation is named as "not one Kaava kept".
- **The custom command:** the shell profiles' rules: the program trimmed, one argument a row, empty rows dropped, control characters refused. The supervisor checks the rest.
- **AA10:** `text.tsx` makes text nodes only. Hidden characters show as `\u{…}` marks (the phone's X9 form). A link shows its full target, and only an http(s) target without hidden characters opens, on a click. An image is named, never loaded. A source test bans the HTML setters in `ui/acp`.
- **AA8 (the UI half, in jsdom):** a permission's card is drawn within the test's 250 ms bound, the tab's click and watch included. A click sends the answer in under 50 ms. The real p95s wait for X10 with the fake agent and the app.
- **Budgets:** main JS 187.17 → 187.63 KB (+0.46; AA1 allows +0.6). Main CSS +0.05 KB. The `AcpUi` chunk is 11.35 KB of its 14 KB.
- **Not in this task:** ACP sessions aren't in the status model's attention queue, toasts or Spy (as ACP-S left the trigger feed for X10). A launch profile isn't picked at start (`profile` is left out).

#### Task X7: The recording (H-A1, needs the user's OK)
**What:** the user's own installs of the first agents (question 5), signed in by the user, in scratch folders, through Kaava's spawn path with a raw JSON-RPC log kept in the scratchpad only.
**Prompts:** about **8 per agent**: start; a short turn; a command that needs permission (allow once); an edit (reject); cancel during a permission; a second prompt during a turn; exit and `session/load`; `session/list`.
**Output:** ACP §7's checks answered in an appendix to the research; cleaned fixtures under `tests/fixtures/acp/<agent>/`; the table's resolve rules confirmed.
**Cost:** on the user's own plan or key per agent. No Claude process runs, so no plugin cost. **1 h** (+ the user's OK; X1–X6 run on the fake until then).

#### Task X8: The phone and ACP sessions
**Files:** the bridge's rule (reads; `AcpAnswer` per question 3), `apps/phone` session view (ACP sessions, the pending permission's tool and command, the conversation's last lines as Peek), and the answer sheet if question 3 says yes: "Allow OpenCode to run `pnpm test --filter api` once?" with **Allow once** / **Reject**, two taps, `based_on` the request id.
**Tests:** PH8 extended; a stale request refused; `allow_always` never offered from the phone; the setting off by default. **1.5 h.**

#### Task X9: Phone approvals, the Claude path
**Files:**
- `notify/words.rs` and `osNotify.ts` (the tool name and waiting kind, one golden);
- `phone_push.rs` (`tool`, `kind`, `link` in `PushPayload`);
- `kaava-ipc/src/phone_push.rs` (the fields);
- `apps/phone`: `public/sw.js` (the tap), `src/alerts.ts` (strict parsing), the session view's waiting card ("Waiting: permission · Bash · `…`", **Open in Claude** first when opened from a push).

**Tests:** PA1–PA4; a session with no link; a link that fails the check at send and again in the worker. **1.5 h.**

*As built (2026-11-29):* `PushPayload` gained `tool?`, `kind?` (`permission | question | dialog`) and `link?`, only on a Needs you; Done and Failed are as before, and ntfy, the webhook and the Windows toast keep their words. The skip switch is `phone_push { op: skip_linked, skip_linked }`, answered with `skip_linked: true` while on; it is kept in the `settings` row `phone_push_skip_linked` (device ids only), and Revoke and Unpair all clear it. While on, that phone gets no Needs you for a session whose push would carry a link. The phone now sends `watch_spy` when the PC lists `spy`, for the waiting card only. Agent text in the card shows hidden characters as `\u{…}`. In headless Chromium a dispatched tap has no user activation, so PA3 checks one `openWindow` to the link and then the fallback (the app told, Open in Claude first, no window). H-PA1 checks the real hand-off.

#### Task X10: Gates, docs and the hands-on rounds
- AA1–AA12 and PA1–PA4, 4 rounds alternated.
- DESIGN §2 and §13: ACP tabs, no provider logos.
- `docs/ROADMAP.md`; "As built" notes.

**Hands-on:**
- **H-A2:** start an OpenCode tab, run a turn with a permission, Stop one, relaunch and Resume.
- **H-PA1** (= the companion's H-P1 plus the tap): with Remote Control on (the user turns it on), a permission waits 60 s; on the real phone, the push names the tool, and one tap opens the session on claude.ai or in the Claude app (iOS and Android noted separately).

**1.5 h** (+ ~1 h wall clock of measuring).

---

## 7. Size, order and parallel work

| Task | What | Agent hours | Depends on | Lane |
|---|---|---|---|---|
| X0 | baseline | 0.5 | — | ACP-S |
| X1 | JSON-RPC over pipes, the fake agent | 2 | — | ACP-S |
| X2 | the adapter, table, launch, resolve | 2 | X1 | ACP-S |
| X3 | the session, events, ring, surfaces | 2 | X2 | ACP-S |
| X4 | answers, Stop, modes | 1.5 | X3 | ACP-S |
| X5 | messages, persistence, resume | 1.5 | X3 (X4 for `AcpAnswer`) | ACP-S |
| X6 | the ACP tab | 3 | X5's fixtures | ACP-D (from X5's fixtures) |
| X7 | the recording | 1 | **H-A1** | any time |
| X8 | phone and ACP sessions | 1.5 | X5; question 3 | ACP-P |
| X9 | phone approvals (Claude) | 1.5 | — (the companion as built) | ACP-P, from the start |
| X10 | gates, docs, hands-on | 1.5 (+ ~1 h wall clock) | all | last |
| | **Total** | **≈ 18** | | |

- **Three lanes:** **ACP-S** (the supervisor: X0 → X1 → X2 → X3 → X4/X5), **ACP-D** (the desktop: X6 once X5's fixtures exist), **ACP-P** (the phone: X9 at once; X8 after X5). With three agents, about 10 agent hours elapsed before X10.
- **X9 is independent** of ACP and can ship first: it needs only the companion as built.
- **Merge friction:** `programs.rs` (a second spawn kind), `server.rs` and `messages.rs` (new variants), `bridge::rule` (the exhaustive list), `notify/words.rs` and `osNotify.ts` (one golden).

**Human checkpoints:**
- **H-Q:** the questions below, before X2 (questions 1–8) and X9 (questions 9–11).
- **H-A1:** the recording (X7): about 8 real prompts per agent, on the user's own installs and accounts.
- **H-A2, H-PA1:** the hands-on rounds (X10). H-PA1 needs 1–2 real Claude prompts with Remote Control on, with the plugin cost stated first.
- Measuring windows: X0 and X10 need a quiet PC (about 1 h each), serialized with other plans.

---

### Measured 2026-11-30 (overnight round)

Main `3b3125c`, bin `perftest-3b3125c`; the method is in the Spy plan's Task 13, "Measured 2026-11-30 (overnight round)". `acpidle` 2 runs, the head alone (`e292a06` has no ACP); the Claude-only idle cases against `perftest-e292a06`, 2 rounds.

| # | Case | Budget | Measured | Verdict |
|---|---|---|---|---|
| AA2 | `acpidle` (new on the measuring branch): a shell shown, 8 fake ACP agents (`kaava-test-fake-acp` as `acp:opencode`) started and Idle; the page 10 s unfocused, then 60 s of the supervisor's switches | 0 wakeups beyond the pipes' blocked reads; 0 timers; 0 bytes to any client | 8 of 8 Idle before the desktop started; the supervisor **0.06** switches a second in all (`main`, `dir-watch-endpoint` 0.02-0.03); no ACP thread awake; UI **0** frames | **PASS** (switches and frames; the bytes to clients and the timers are not counted by the case) |
| A Claude-only user | `idlewake` and `idle`, head against `e292a06` | level | supervisor 0.06-0.07 against 0.05-0.14 switches a second; K2 unfocused 0 frames in both; no ACP thread | **PASS** |
| K7 | `pnpm k7` | the ACP UI lazy | `AcpUi` **11.35 / 14 KB**, lazy; main JS 187.76 / 200 (+0.60 since `e8a7424`) | **PASS** |

- **The case:** `ui-perf.ps1 -Case acpidle` copies nothing itself. `kaava-test-fake-acp.exe` is built with `cargo build --profile release-supervisor -p kaava-supervisor --bin kaava-test-fake-acp` and copied into the bin. `ui-perf.mjs acp` writes each folder's `.kaava-fake-acp\script.json` (`initialize`, `session/new`, then nothing), sends `client_features` `acp`, `acp_sessions` and an `acp_start` per folder, and waits until all are Idle. The agents outlive the connection (checked headless).

## 8. Risks

1. **An agent's ACP is thinner than its TUI** (no compaction view, no slash-command menu at first). *Mitigation:* the agent's own TUI is always one **New tab** away, as a shell tab; AX3's opt-ins come one by one.
2. **v1 agents drift, or move to v2 only.** *Mitigation:* capabilities are checked, unknown updates ignored and counted, fixtures pinned to versions; v2 is its own later task (question 8).
3. **A permission request goes unanswered for hours** (the user is away). *Mitigation:* that is the honest state (Needs you, the push); the agent waits, as Claude's dialog does. Nothing answers by itself (AA4).
4. **Agent text tries to act** (a link, an image fetch, hidden characters in a command). *Mitigation:* AX9, AA10.
5. **A mode reduces oversight** (Gemini's `auto-approve`). *Mitigation:* only the user's click, with §2.4's sheet; Kaava never picks one.
6. **Windows starts differ from the docs** (npm entries, Cursor's `.cmd`, Kiro without a Windows build). *Mitigation:* the recording; an agent not confirmed is listed as "not checked on Windows" in the menu's tooltip; the custom command.
7. **The tap doesn't hand off on iOS.** *Mitigation:* the fallback opens the session with **Open in Claude** first (two taps); H-PA1 says which platforms hand off.
8. **Two pushes for one dialog** (Claude's and Kaava's). *Mitigation:* question 11.
9. **The tool name leaks something** on a lock screen (an MCP tool named after a project). *Mitigation:* PA1's character rule and cap; Minimal stays the default; the user can turn the tool word off (question 9).

## 9. Deferred

| What | Why | Where |
|---|---|---|
| ACP v2 | Preview, not frozen (ACP §1.1) | after it is stable; one task: version routing |
| `elicitation` (form questions), `subagents`, `plan` operations, `session.notices`, `session.compaction`, slash commands | each needs its own view; the first cut is messages, tools, plans and permissions | one by one, after X10 |
| `fs` and `terminal` capabilities | Kaava would write files and run commands for the agent (hard rules) | not planned |
| Claude and Codex over ACP | they keep their real terminal tabs | not planned |
| Installing agents from the registry, or reading it online | Kaava installs nothing (AP13's spirit; adapters plan §9) | not planned |
| ACP agents in isolated worktrees Kaava makes | needs the mutating git wrapper (AP12) | with the repo-safety mutating work |
| `session/fork` | v2, and the UI for it | with v2 |
| Answering a Claude dialog from the phone | Remote Control's job; MC2 forbids keys | not planned |

---

## Questions for the user

1. **ACP only for agents other than Claude and Codex.** Claude and Codex keep their real terminal tabs, and Kaava doesn't offer `claude-agent-acp` or `codex-acp`, which would swap the real TUI for an adapter's. *Recommended: yes.*
2. **Kaava answers an ACP permission request only with your click** on one of the agent's own options. There is no auto-approve mode in Kaava: T3 Code's default is "Full access", which approves automatically. An agent's own less-asking mode is set only by your click, after a sheet that names it. *Recommended: yes.*
3. **May the phone answer an ACP agent's permission request?** Unlike a Claude dialog, this needs no keys: the answer is a structured reply, so your confirmed tap would be the answer.
   - **(a)** No: the phone shows it and says "answer on the PC".
   - **(b)** Yes, **Allow once** and **Reject** only, two taps, behind its own setting, off by default.
   - **(c)** As (b), plus the agent's "always" options.

   *Recommended: (b).*
4. **Kaava gives ACP agents no file system and no terminals** (AX3). The agent uses its own tools and asks its own permissions, so Kaava never writes a file or runs a command for it. *Recommended: yes.* The recording checks that Gemini CLI works this way.
5. **The first agents to record (H-A1):** OpenCode (MIT, a native Windows exe, the fullest v1 support) and Gemini CLI (Apache-2.0, ACP's reference agent), about 8 prompts each on your own accounts. Cursor next, if you use it. *Recommended: OpenCode and Gemini CLI.*
6. **Where Kaava's list of ACP agents comes from:** a built-in table pinned at release, plus a **Custom ACP command** (an exe you pick and literal arguments). The alternative is reading the ACP registry online. Kaava installs nothing either way. *Recommended: the built-in table and the custom command; no online registry.*
7. **The Rust side:** Kaava's own small JSON-RPC client over its existing `tokio` and `serde_json`, or the official `agent-client-protocol-schema` crate for the types (pinned exactly, its build cost measured). *Recommended: Kaava's own client, with the schema crate's types* if their build cost stays under 15 s and 300 KB of exe; otherwise hand-written types for the subset in §2.5.
8. **ACP v1 only until v2 leaves Preview** (AX1). *Recommended: yes.*
9. **What the "Needs you" push shows on the lock screen.** Recommended: the session and the tool ("App · S03 needs you · Bash"), with the command shown only inside the Kaava app. The review plan's rule says a push never carries a command. The alternative, the command's first line on the lock screen, would be an opt-in level. *Recommended: the tool on the lock screen, the command in the app.*
10. **The push carries the session's Remote Control link,** encrypted with the rest and never shown, so one tap opens it even when the PC can't be reached. *Recommended: yes.*
11. **Claude's own "Push when actions required"** may also notify you for the same dialog. Should Kaava skip its Needs-you push for a Claude session that has a Remote Control link? *Recommended: no, keep Kaava's,* since it names the project and chip across the whole workspace, with a per-phone switch "Skip Needs you when Remote Control will tell me", off by default.

## Decided 2026-11-29 (the user)

- **Questions 1, 2, 4–8:** accepted as recommended. ACP is for agents other than Claude and Codex, which keep their terminal tabs. Only the user's click answers a permission. ACP agents get no file access and no terminals from Kaava. Kaava ships a built-in agent list plus a custom command, and its own small client. It supports v1 only. OpenCode and Gemini CLI are recorded first.
- **Question 3, (c):** the phone may answer an ACP permission request with Allow once, Reject, and the agent's own "always" options.
  - It sits behind its own phone setting, off by default.
  - Every answer is a confirmed tap.
  - An "always" answer also names, on its confirm step, what it allows from then on.
- **Questions 9–11, as recommended:**
  - The lock screen shows the session and tool ("App · S03 needs you · Bash"); the command shows only inside the app.
  - The push carries the Remote Control link, encrypted and never shown.
  - Kaava's push stays on, with a per-phone switch (off by default) to skip it when Claude's own push covers the same dialog.
