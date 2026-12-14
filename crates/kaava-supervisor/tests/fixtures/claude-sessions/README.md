# Claude Code sessions: transcript and pid-file fixtures

Test data for the session linker and the recovery brief, from `docs/research/2026-11-25-claude-sessions.md`.

## How they were made

- **Claude Code 2.1.330** (native `claude.exe`), Windows 11 26200, scratch folders only. Interactive runs were spawned the way the supervisor spawns a Claude tab (`programs::spawn_spec`, bundled OpenConsole, 120 x 30); `-p` runs went through the same path.
- Each file is a **cleaned copy** of a real scratch transcript, made by a throwaway script:
  - dropped record types: `api-request`, `api-request-blob`, `api-request-shape`, `attachment`, `data-flow-*`, `atis-latch`, `session-owner`, `bridge-session`, `tools-used`, `cost-state`, `file-history-snapshot`, and `system` / `stop_hook_summary`;
  - dropped fields: everything not listed in the doc's record table (account ids, request ids, usage, slugs, hook details);
  - `thinking` blocks become `"[dropped]"`; strings are cut to 100 characters with `…[truncated]`;
  - the home folder is `C:\Users\USER`, the scratch root `C:\Users\USER\scratch`, Claude's temp key `TEMPKEY`, the research session's id `SESSION`.
- Record order, `uuid` / `parentUuid` chains, session ids, timestamps and the record types kept are as Claude Code wrote them.
- `.gitattributes` keeps every byte (`-text`), so `truncated-mid-line.jsonl` keeps its missing final newline.

## Files

| File | What it shows |
|---|---|
| `clear-then-killed-mid-tool.jsonl` | The session `/clear` started (`derived-from` `via: "clear"`), one prompt, then the tab closed while `ping` ran. The last conversation record is an `assistant` `tool_use` with no `tool_result`: **the tool call in flight**. |
| `resumed-after-kill.jsonl` | What `claude --resume <id>` appended to that file: a `tool_result` with `is_error: true`, `toolDenialKind: "interrupted"` and the "[Tool call interrupted…]" text, an `assistant` "No response requested.", one prompt; then a `-p --resume` **from another folder**: same file, records with the other `cwd`. |
| `forked.jsonl` | Head of a `--fork-session` copy: a new session id, `derived-from` listing `clear` then `fork`, the source's records re-stamped with the new id (same `uuid`s). |
| `worktree-subagent-compact-relocated.jsonl` | A `claude --worktree wt1` session: `worktree-state` (with `originalHeadCommit`), a `Write`, a background `Agent` call and its `<task-notification>`, then `/compact` (`derived-from` `via: "compact"`, `system` / `compact_boundary` with `compactMetadata`, the `isCompactSummary` user record), then exit with "Keep worktree" (`relocated`, `worktree-state` null). Claude Code **moved this file** from the worktree's project folder to the main checkout's on exit. |
| `subagent-sidechain.jsonl`, `subagent.meta.json` | The subagent's own transcript (`<session>/subagents/agent-<id>.jsonl`, every record `isSidechain: true` with `agentId`) and its meta file. |
| `subagent-effort.meta.json` | A meta file in the shape Claude Code 2.1.330 writes for an agent launched with a model and an effort named (`launchedOnNamedModel`, `model` the alias asked for, `effort`, `pickedEffortModel` the model it runs on). Description and ids made up. |
| `permission-denied.jsonl` | Manual mode: a `Write` waiting on permission, then denied (`tool_result` `is_error`, then "[Request interrupted by user for tool use]"). |
| `truncated-mid-line.jsonl` | **Synthetic damage**: `clear-then-killed-mid-tool.jsonl` with its last record cut in half and no final newline. |
| `plugin-sdk-noise.jsonl` | A transcript another program wrote into the same project folder (a plugin's Agent SDK, bundled Claude Code 2.0.77): no `entrypoint`, a different `version`, first record `queue-operation`. The linker must never pick it. Prompt and reply text replaced. |
| `bash-result-ok.jsonl` | **Synthetic** (the Spy plan's Task 1: field names from a structure-only read of real transcripts, every value made up): two `Bash` calls and their results, `is_error: false`; the second's output spilled to `tool-results\` (a `<persisted-output>` content, `persistedOutputPath` and `persistedOutputSize`). |
| `bash-result-failed.jsonl` | **Synthetic**: a `PowerShell` call failing (`is_error: true`, an `Exit code 101` line, `toolUseResult` a string), and a `Bash` call timed out (`interrupted`, `timedOutAfterMs`). No exit code field exists. |
| `bash-checks.jsonl` | **Synthetic** (the Spy plan's Task 11; the Task 1 shapes, every value made up), session `7c2e9a14-3b6d-4f80-a5c1-9d0e2f4b6a38`: shell calls naming build and test runners and their results. A chained PowerShell line (`pnpm test; if ($?) { pnpm typecheck }`, a vitest summary in its output, with a marker the checks must never keep); `echo cargo test` (not a check); `cargo test 2>&1 \| tail -3` whose summary says FAILED; a `run_in_background` `pnpm build` (launched, then ended `failed` by a `queue-operation` notification naming its call); an interrupted `cargo test`; a `go test` with no result yet; a `pnpm test` whose error result has no `Exit code` line; and a `cargo build` whose command goes on past its first line (a marker on the second). |
| `subagent-foreground.jsonl` | **Synthetic**: a foreground `Agent` call and its result (`status: "completed"`, `agentId`, totals); then a background one, launched, ended `killed` by a `queue-operation` `enqueue` and an `attachment` `queued_command` (how 2.1.330 mostly delivers a `<task-notification>`); then a prompt that only quotes a notification (not an end). Session `5a1d3c2e-0b7f-4c3a-9e21-6f4d8b2a1c90`. |
| `usage-split-records.jsonl` | **Synthetic** (the quota forecaster's Task 1: field names from a structure-only read, every value made up). A main session (`3f6c2a91-5e0d-4b7a-9c18-0a2e4d6b8f13`, 2.1.330, `cli`): message A written as 3 records (`thinking`, `text`, `tool_use`) with one `message.id`, one `requestId` and identical `usage`; message B as 2 records whose `output_tokens` grows (35, then 1 290: the last is the largest, as in every real group that differed); message C in one record; a `<synthetic>` message with zero usage and no `requestId`. **Expected totals, one count per message, the largest output:** input 12, output 1 775, cache creation 13 200 (all 1 h), cache read 78 900; 3 API messages (4 with the synthetic one). |
| `usage-subagent.jsonl` | **Synthetic**: that session's subagent file (`<session>/subagents/agent-a3f09c2d7b81e4650.jsonl`): `isSidechain: true`, `agentId`, `attributionAgent`, the parent's `sessionId`. Message D in 2 identical records (`claude-opus-5-5`), E in one (`claude-fable-5-2`). **Expected:** input 8, output 860, cache creation 9 500, cache read 8 000; by model, opus 3 / 640 / 8 000 / 0 and fable 5 / 220 / 1 500 / 8 000. |
| `limit-hit.jsonl` | **Synthetic**: session `8d0b7e52-1c94-4a3f-b6e2-5f9a0c3d1e74`: one reply (input 10, output 300, cache creation 2 000, cache read 40 000), then a **limit hit** at 14:20:02: an `assistant` record with `isApiErrorMessage: true`, `error: "rate_limit"`, `apiErrorStatus: 429`, `apiErrorParams.rate_limit_info` (`status: "rejected"`, `rateLimitType: "seven_day_overage_included"`, `resetsAt` 1796029200 = 2026-11-30 09:00 UTC, in epoch seconds), the same in `quotaLimits`, model `<synthetic>`, zero usage. Then two API errors that are **not** limits (`server_error`, `authentication_failed`). |
| `sdk-background-usage.jsonl` | **Synthetic**: an Agent SDK session (`entrypoint: "sdk-ts"`, 2.1.325, as a plugin's) in the same project folder: message G in 2 identical records, H in one; cache writes at the 5-minute rate. **Expected:** input 5, output 240, cache creation 5 600 (all 5 m), cache read 5 200. |
| `sdk-background-usage-2.0.77.jsonl` | **Synthetic**: the older SDK layout (a plugin's bundled Claude Code 2.0.77, an `agent-<hex>.jsonl` at project level): no `entrypoint`, the older `usage` keys (no `iterations`, `server_tool_use`, `output_tokens_details`; `inference_geo: "not_available"`), a subagent's records inline (`isSidechain: true` with `agentId`). **Expected:** input 2 100, output 105, no cache, `claude-haiku-4-5-20251001` (a dated id). |
| `pid-file-waiting.json` | `~/.claude/sessions/<pid>.json` of the P13 run while it waited on a permission prompt. Hash-like fields are `REDACTED`; `procStart` is illustrative (the real value is the process creation time as a FILETIME). |

## Project-folder names (for the encoder's tests)

Claude Code 2.1.330 names `~/.claude/projects/<name>` by replacing every UTF-16 code unit that is not `[A-Za-z0-9]` with `-`, and, past 200 characters, keeping the first 200 and adding `-` plus base 36 of the absolute 32-bit Java-style hash of the full path. The rule matched a real 238-character scratch path exactly. Vectors (placeholder paths):

| cwd | folder |
|---|---|
| `C:\Users\USER\Documents\Coding Projects\kaava-IDE` | `C--Users-USER-Documents-Coding-Projects-kaava-IDE` |
| `C:\Users\USER\repo\.claude\worktrees\wt1` | `C--Users-USER-repo--claude-worktrees-wt1` |
| `D:\work\a_b.c 😀` | `D--work-a-b-c---` (the emoji is two code units) |
| `C:\Users\USER\scratch\long\ü space.dir\pad_` + 40 × `a` + `\pad_` + 48 × `b` + `\pad_` + 74 × `c` | first 200 characters, then `-q9ustv` |
