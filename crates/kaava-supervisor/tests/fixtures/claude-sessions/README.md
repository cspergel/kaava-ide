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
| `permission-denied.jsonl` | Manual mode: a `Write` waiting on permission, then denied (`tool_result` `is_error`, then "[Request interrupted by user for tool use]"). |
| `truncated-mid-line.jsonl` | **Synthetic damage**: `clear-then-killed-mid-tool.jsonl` with its last record cut in half and no final newline. |
| `plugin-sdk-noise.jsonl` | A transcript another program wrote into the same project folder (a plugin's Agent SDK, bundled Claude Code 2.0.77): no `entrypoint`, a different `version`, first record `queue-operation`. The linker must never pick it. Prompt and reply text replaced. |
| `bash-result-ok.jsonl` | **Synthetic** (the Spy plan's Task 1: field names from a structure-only read of real transcripts, every value made up): two `Bash` calls and their results, `is_error: false`; the second's output spilled to `tool-results\` (a `<persisted-output>` content, `persistedOutputPath` and `persistedOutputSize`). |
| `bash-result-failed.jsonl` | **Synthetic**: a `PowerShell` call failing (`is_error: true`, an `Exit code 101` line, `toolUseResult` a string), and a `Bash` call timed out (`interrupted`, `timedOutAfterMs`). No exit code field exists. |
| `subagent-foreground.jsonl` | **Synthetic**: a foreground `Agent` call and its result (`status: "completed"`, `agentId`, totals); then a background one, launched, ended `killed` by a `queue-operation` `enqueue` and an `attachment` `queued_command` (how 2.1.330 mostly delivers a `<task-notification>`); then a prompt that only quotes a notification (not an end). Session `5a1d3c2e-0b7f-4c3a-9e21-6f4d8b2a1c90`. |
| `pid-file-waiting.json` | `~/.claude/sessions/<pid>.json` of the P13 run while it waited on a permission prompt. Hash-like fields are `REDACTED`; `procStart` is illustrative (the real value is the process creation time as a FILETIME). |

## Project-folder names (for the encoder's tests)

Claude Code 2.1.330 names `~/.claude/projects/<name>` by replacing every UTF-16 code unit that is not `[A-Za-z0-9]` with `-`, and, past 200 characters, keeping the first 200 and adding `-` plus base 36 of the absolute 32-bit Java-style hash of the full path. The rule matched a real 238-character scratch path exactly. Vectors (placeholder paths):

| cwd | folder |
|---|---|
| `C:\Users\USER\Documents\Coding Projects\kaava-IDE` | `C--Users-USER-Documents-Coding-Projects-kaava-IDE` |
| `C:\Users\USER\repo\.claude\worktrees\wt1` | `C--Users-USER-repo--claude-worktrees-wt1` |
| `D:\work\a_b.c 😀` | `D--work-a-b-c---` (the emoji is two code units) |
| `C:\Users\USER\scratch\long\ü space.dir\pad_` + 40 × `a` + `\pad_` + 48 × `b` + `\pad_` + 74 × `c` | first 200 characters, then `-q9ustv` |
