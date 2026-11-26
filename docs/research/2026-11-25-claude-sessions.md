# R: Claude Code sessions (research, 2026-11-25)

This is the research step "R: Claude Code sessions" in `docs/ROADMAP.md` §3. It feeds the Phase 1 build of **session recovery** (one-click Resume of the exact conversation, and a recovery brief when resume isn't possible) and, later, the read-only **Spy**. It also answers the repo-safety doc's open question about `--resume`, `--fork-session` and worktrees (`docs/research/2026-11-24-repo-safety.md`, "Needs the user's decision", item 2).

- **Run here** with the user's OK: **13 real Claude Code prompts** (list in section 1), all in new scratch folders under the session scratchpad (`…\scratchpad\research-claude\`), one of them a throwaway git repo. Interactive runs went through Kaava's own spawn path (`programs::spawn_spec`, bundled OpenConsole, 120 x 30), as in the terminal-signals research. `claude` ran as the user runs it: their settings, no flags beyond the one under test, no environment changes.
- **Read, structure only:** the record types and field names of the user's existing transcripts (63 project folders, 2 547 `.jsonl` files, versions 2.0.77 to 2.1.330), and the field names of the live per-process files in `~/.claude/sessions/`. No content, prompt, path or output from them is copied here or into the fixtures.
- **Read, code:** Claude Code 2.1.330's bundled JavaScript inside `claude.exe`, for the folder-name rule and the per-process file's writer. Quoted only as far as needed.
- **Not done:** no config changes, no `claude config`, no edits under `~/.claude`. Claude itself wrote what it always writes (transcripts, pid files, two trust entries for scratch folders in `~/.claude.json`). The user's Kaava, its supervisor and `%LOCALAPPDATA%\Kaava` were not touched. No Windows Terminal, no downloads, no posts. Every process started here was ended by its PID; none is left running.

## Answers

1. **Transcripts** live at `~/.claude/projects/<folder>/<session-id>.jsonl`. `<folder>` is the working directory with **every character other than `A–Z a–z 0–9` turned into `-`**: `C:\Users\…\Coding Projects\kaava-IDE` → `C--Users-…-Coding-Projects-kaava-IDE`, a worktree's `\.claude\` → `--claude-`. Past 200 characters Claude keeps the first 200 and adds `-` and a base-36 hash of the full path. This is documented, and the exact rule (from the code) matched a real 238-character path with a space and a `ü`. Subagents get their own files under `<folder>/<session-id>/subagents/`. **The file appears at the first prompt, not at start:** a session that was opened and never prompted has no transcript and nothing to resume.
2. **Link a tab by its process, not by watching folders.** Every interactive Claude Code 2.1.330 process writes `~/.claude/sessions/<pid>.json` 0.7–1.6 s after it starts (after the trust dialog, if one is shown). It holds `pid`, **`sessionId`**, `cwd`, `startedAt`, `procStart` (the process creation time as a Windows FILETIME), and a live **`status`** (`busy`, `waiting` with `waitingFor`, `idle`). Claude rewrites `sessionId` on `/clear`, `/resume` and fork, rewrites `cwd` when the session moves, and deletes the file on a clean exit. Kaava knows its child's PID and creation time from `CreateProcess`, so the match is exact: it was right in **every one of 18 launches here**, including two sessions started 62 ms apart in the same folder. The folder-watching approach is **unreliable on this machine**: a plugin writes its own transcripts into the same folders, and in the first test the first new transcript after the tab started was the plugin's, not Claude's (section 5).
3. **`claude --resume <id>` in the same folder works and is what Kaava's Resume button should run.** The same file is appended (no new file), the pid file shows the resumed id, and the screen redraws the whole conversation. A tool call that was running when the process died is **not rerun**: the screen shows "No result recorded for 1 call … Interrupted · What should Claude do instead?", and Claude writes an error `tool_result` saying the outcome is unknown. Background tasks and subagents that were running are lost. `--fork-session` writes a new file with a new id and leaves the original untouched. Resume by id also works **from another folder**: it appends to the original file, whose later records then carry the other `cwd`.
4. **The brief comes from the transcript's tail plus Kaava's own data.** The transcript gives the last user prompt, the last assistant text, the tool call in flight (a `tool_use` with no matching `tool_result`), files written or edited, subagents, and compaction. Git state and the last screen come from Kaava: it records `HEAD` and the branch at spawn, keeps the tab's screen in its engine, and runs the read-only git wrapper. Compaction never removes records from the file, so the brief can read before and after a compaction. A torn last line is skipped. A missing transcript gives a brief from Kaava's data alone.
5. **Spy:** subagents are separate files (`<session>/subagents/agent-<id>.jsonl` plus `.meta.json`, every record `isSidechain: true`). The parent's `Agent` tool call, its result (`agentId`, `status: "async_launched"`) and a later `<task-notification>` mark the start and end. Teammates (agent teams, experimental, off here) keep their state in `~/.claude/teams/` and `~/.claude/tasks/`. The pid file's `status` is a cheap, documented-shape "working / needs you / idle" for the rail.
6. **Versions:** tested on **Claude Code 2.1.330** (build 2026-11-20). Documented: the transcript location and folder rule, that the entry format "is internal … and changes between versions", that `sessions/` "holds one small file per running session", and `claude agents --json`, "the supported way to read session state", whose fields (`pid`, `sessionId`, `status`, `waitingFor`) are the pid file's. Observed only: the pid file's format, and every record type. Pin the fixtures to 2.1.330, and make the linker drop to "not linked" (never guess) when any check fails (section 10).

## The recommended linker

1. **At spawn** the supervisor already has the child's PID. It also reads the process creation time (`GetProcessTimes`), and records in Kaava's own store: tab, PID, creation time, the cwd string exactly as passed, and, when the cwd is in a git repo, `HEAD` and the branch (through the read-only git wrapper).
2. **Watch `~/.claude/sessions/`** with one directory watcher for the whole supervisor, filtered to the PIDs of Kaava's Claude tabs. On each change of `<pid>.json`, read it (it is small; a read can race a write, so retry once on a JSON error) and accept it only if `pid` equals the child's PID **and** `procStart` equals the child's creation time. That second check rules out a reused PID and a stale file.
3. **Link:** store `sessionId`, `cwd` and `status`. Every later change of `sessionId` (`/clear`, `/resume`, `/branch`, fork) is a new link for the same tab; keep the history (the brief and the Spy use it). Persist each change at once, so a crash or reboot keeps the last known id.
4. **Find the transcript by id:** `projects/<encode(cwd)>/<sessionId>.jsonl` first. If it isn't there, look for `<sessionId>.jsonl` in every project folder: there are 63 here, so this costs a directory listing each. Claude can move the file (worktree exit, `/cd`) or write it under another folder (resume from another cwd).
5. **Process gone:** a clean exit deletes the pid file; Kaava also sees its child exit. A killed process leaves a stale file, which Claude itself clears later (here another Claude process removed it about 100 s after the kill; the docs say "on the next launch"). Kaava never deletes it.
6. **Cross-checks, not polling:** the exit screen's "Resume this session with: claude --resume `<id>`" line (when present), and `claude agents --json --cwd <cwd>` (documented, 0.6 s, read-only) when the pid file is missing or doesn't parse.

**Reliability:**

| Method | Read-only | Documented | Observed here | Fails when |
|---|---|---|---|---|
| **Pid file by PID + `procStart`** (recommended) | yes | the file's existence and purpose; the fields via `claude agents --json` | 18 / 18 launches: interactive, `-p`, twins, `/clear`, in-session `/resume`, `--resume`, fork, `--session-id`, `--worktree`, lowercase cwd | the format changes; a future setting stops registration (the writer is skipped under conditions not traced here) |
| **`claude agents --json`** | as far as observed (it spawns a Claude process) | yes, "the supported way" | listed the scratch session with `pid`, `sessionId`, `status` in 0.6 s; started no daemon | agent view turned off (`disableAgentView`); costs a process per call |
| **Exit-screen line** "Resume this session with: …" | yes | no | on every clean `/exit` of a session that had a prompt | crash, kill, closed tab; a session with no prompt prints nothing |
| **New transcript in the encoded-cwd folder** | yes | the location only | **wrong on the first try** (picked a plugin's file); with filters (`entrypoint: "cli"`, the running version, the first prompt equal to what the tab sent) it found the right file in each case checked by hand | no prompt yet; two tabs sending the same first prompt; `/clear` and resume (no new file, or a file in another folder) |
| `~/.claude/history.jsonl` (`display`, `project`, `sessionId`, `timestamp`) | yes | yes (prompt history) | not tested as a linker | prompts only; holds prompt text, so Kaava should not read it |

## 1. Method

- **Driver** (throwaway, in the scratchpad, not committed): the terminal-signals recorder with one change, extra `claude` arguments after `--`. It builds the session exactly as the supervisor does: `programs::spawn_spec(Program::Claude, cwd, 120, 30)`, the user's fresh environment (so nothing from this agent's own Claude session leaked in, except in P1), the bundled OpenConsole, input through `send_input`. Screens were read by replaying the recording through the session engine.
- **Watcher** (throwaway): every 25 ms it listed `~/.claude/sessions/*.json` (logging only files whose `cwd` was in the scratch folder) and every file under the scratch folders' project folders (size, inode). Times below come from it.
- **Versions:** Claude Code 2.1.330 (native `claude.exe` via the npm shim, build 2026-11-20T17:34:37Z), Opus 5.5 at high effort, Windows 11 26200, OpenConsole 1.25.261109001. The user's settings that matter (read, not changed): `tui: fullscreen`, default permission mode auto, two Stop hooks, a status line, Remote Control at startup, and the episodic-memory plugin.

**The 13 prompts:**

| # | Run | What it tested |
|---|---|---|
| P1 | `claude -p "What is 2+2? …"` from this agent's shell (inherited its environment; every later run used the driver) | print mode: pid file, transcript timing |
| P2 | interactive, folder `a`, after accepting the trust dialog | first-prompt file creation |
| P3 | accidental: `/clear` typed through Git Bash became `C:/Program Files/Git/clear` and was sent as a prompt (the same path-conversion slip as in the signals research) | — |
| P4 | after a real `/clear`: "Run `ping -n 30 127.0.0.1` …", tab closed mid-ping | tool call in flight; `/clear` |
| P5 | `claude --resume <id>` in `a`: "Did that ping finish?" | resume screen; the in-flight call |
| P6 | `claude -p --continue` in `a` | which session `--continue` picks |
| P7 | `claude -p --resume <id> --fork-session` | fork |
| P8 | `claude -p --session-id <uuid>` in `b` | `--session-id` |
| P9 | `claude -p --resume <id>` from `b` (the session belongs to `a`) | resume from another cwd |
| P10 | `claude --worktree wt1` in a throwaway repo: a todo list, `Write notes.txt`, one background subagent | worktree, files touched, subagent files |
| P11 | `/compact` in the same session | compaction |
| P12 | `claude -p` in a 238-character cwd with a space and `ü` | the folder-name rule past 200 characters |
| P13 | manual mode, "Create perm.txt", permission denied | `waiting` in the pid file |

No-prompt runs: two sessions started 62 ms apart (one then hard-killed, one closed), in-session `/resume <id>`, a lowercase-spelled cwd, two concurrent `--resume` of one session, `--resume` of the worktree session from the main checkout, interactive `--continue`, and `claude agents --json`.

## 2. Where transcripts live

| Path under `~/.claude/` | What | Notes |
|---|---|---|
| `projects/<folder>/<session-id>.jsonl` | the conversation | append-only in every run here (inode kept, size only grew). The docs also name `<session>.orphaned-…jsonl` and `.jsonl.superseded-…`: copies Claude set aside, ignore them |
| `projects/<folder>/<session-id>/subagents/agent-<id>.jsonl` and `.meta.json` | one per subagent | the meta file is written to a `.tmp` and renamed |
| `projects/<folder>/<session-id>/tool-results/` | large tool outputs spilled out of the transcript | |
| `projects/<folder>/agent-<7 hex>.jsonl`, and `<uuid>.jsonl` with `version` 2.0.77 | **not the user's sessions**: written by Agent SDK clients that bundle an old Claude Code (here the episodic-memory plugin) | 1 478 `agent-*.jsonl` at project level across the user's folders, all 2.0.77; 1 174 new files appeared in the scratch folders in about 20 minutes |
| `projects/<folder>/memory/` | auto memory | not session data |
| `sessions/<pid>.json` (+ a `<pid>.<hash>.key`) | one per running Claude process | the linker's source. The `.key` file was not read |
| `file-history/<session-id>/` | pre-edit snapshots for checkpoints | |
| `session-env/<session-id>/` | hook environment scripts | |
| `tasks/`, `teams/` | task lists and agent teams | none on this machine |
| `history.jsonl` | typed prompts with `project` and `sessionId` | prompt text: Kaava should not read it |

**The folder name** (Claude Code 2.1.330, from the bundled code; documented in words in [sessions](https://code.claude.com/docs/en/sessions)):

```js
const MAX = 200;
function hash(s) { let h = 0; for (let i = 0; i < s.length; i++) h = (h << 5) - h + s.charCodeAt(i) | 0; return h; }
function folder(cwd) {
  const n = cwd.replace(/[^a-zA-Z0-9]/g, "-");
  return n.length <= MAX ? n : `${n.slice(0, MAX)}-${Math.abs(hash(cwd)).toString(36)}`;
}
```

- It works on **UTF-16 code units**: `ü` is one `-`, an emoji two. The Rust port must use `encode_utf16()`, not bytes or chars.
- **Drive letter and case are kept as given.** A tab started with `c:\users\…` gets the folder `c--users-…`, which on NTFS is the same folder as `C--Users-…`, so the transcript lands in the same place. But **the trust check is case-sensitive**: the lowercase spelling of an already trusted scratch folder showed the trust dialog again. Kaava must start Claude with the cwd spelled exactly as the user's own tabs spell it (the canonical path) and resume with the same string.
- Worktrees get their own folder (`…-repo--claude-worktrees-wt1`), not the main checkout's.
- The ported rule, run over the user's live sessions, matched 6 of 6 pid files' folders and 73 of 74 transcripts' first `cwd` (the one miss is the scratch worktree session that Claude moved, section 6). Test vectors are in the fixtures README.
- An override exists for hosted setups: `CLAUDE_CODE_PROJECT_DIR_NAME` with `CLAUDE_CONFIG_DIR`, documented. Kaava doesn't set either; if a user does, the pid file's id plus the search-by-id step still find the file. `CLAUDE_CONFIG_DIR` moves `~/.claude` as a whole: read it from the tab's environment.

## 3. Record types that matter

One JSON object per line, UTF-8. **Split on `\n` only.** Strings can hold U+2028 and other characters that "universal newline" readers treat as line breaks: splitting that way gave 112 unparseable "lines" across the user's files, and splitting on `\n` gave none.

| `type` | Fields that matter | Use |
|---|---|---|
| `user` | `uuid`, `parentUuid`, `sessionId`, `timestamp`, `cwd`, `gitBranch`, `version`, `entrypoint` (`cli`, `sdk-cli`, `sdk-ts`, `sdk-py`), `isSidechain`, `isMeta`, `isCompactSummary`, `promptId`, `permissionMode`; `message.content` is a string (a typed prompt or a command wrapper) or blocks (`text`, `image`, `tool_result` with `tool_use_id`, `is_error`); `toolUseResult` (structured result), `toolDenialKind` (`interrupted` for a call lost to a dead process), `sourceToolAssistantUUID` | prompts, tool results |
| `assistant` | the same envelope; `message.content` blocks `text`, `thinking`, `tool_use` (`id`, `name`, `input`); `message.stop_reason` (`tool_use`, `end_turn`, `stop_sequence`); `message.model`; `isApiErrorMessage`, `error` on API errors | replies, tool calls |
| `system` | `subtype`: `compact_boundary` (with `compactMetadata.trigger` `manual`/`auto`, `preTokens`, `postTokens`, `preservedSegment`; `parentUuid: null`, `logicalParentUuid`), `turn_duration`, `stop_hook_summary`, `local_command`, `away_summary`, `informational`, `api_retry`, `scheduled_task_fire` | compaction, turn ends |
| `attachment` | `attachment.type`: `environment`, `file`, `edited_text_file`, `hook_success`, `queued_command`, `task_status`, `compact_file_reference`, `prompt_snapshot`, … | mostly context Claude sends; skip |
| `last-prompt` | `lastPrompt`, `leafUuid` | **a hint only**: after a fork it still held the source's last interactive prompt |
| `ai-title`, `custom-title`, `agent-name` | `aiTitle`, `customTitle`, `agentName` | the tab's label |
| `derived-from` | `sessions: [{type, id, via}]`, `via` one of `clear`, `fork`, `compact`, `subprocess` | **the parent/child link between sessions** |
| `worktree-state` | `worktreeSession`: `originalCwd`, `worktreePath`, `worktreeName`, `worktreeBranch`, `originalBranch`, **`originalHeadCommit`**; `null` after leaving the worktree | the brief's diff base for worktree sessions |
| `relocated` | `relocatedCwd` | the session moved; resume there |
| `file-history-delta` / `-snapshot` | `trackingPath` (relative), `backup.realParentDir`, `messageId` | files Claude edited |
| `queue-operation` | `operation` (`enqueue`, `dequeue`, `remove`, `popAll`) | prompts queued while busy |
| `mode`, `permission-mode`, `cost-state`, `pr-link`, `tools-used`, `session-owner`, `bridge-session`, `api-request*`, `data-flow-*`, `atis-latch`, `frame-link`, `artifact-*` | | skip. `api-request-blob` records hold the system prompt and tool lists (tens of KB each): a "2+2" turn made a 365 KB transcript |
| subagent files only: `fork-context-ref` | `parentSessionId`, `parentLastUuid` | a forked subagent's link to its parent |

Older layout (2.0.77, still written by SDK clients here): subagent records inline in the main file with `isSidechain: true` and `agentId`, and `agent-*.jsonl` files at project level. No `summary` records were found in any version on this machine.

## 4. When files are written

| Event | `sessions/<pid>.json` | Transcript |
|---|---|---|
| Interactive start, trusted folder | written 0.7–1.6 s after process creation, `status` null then `idle` | **none** |
| Interactive start, untrusted folder | none while the trust dialog shows; written on "Yes, I trust this folder" | none |
| First prompt | `status: busy` | **created about 0.8 s after Enter**, with the session-start records held back until then (their timestamps are from the start) |
| Working, waiting on permission, idle | `busy`, then `waiting` + `waitingFor: "permission prompt"` (also `input needed`, `sandbox request`, `worker request`, `dialog open`), then `idle`, each within a second | the `tool_use` is written before the permission answer |
| `/clear` | `sessionId` changes within 1 s | **a new file at once** (the `/clear` command records, `derived-from` `via: "clear"`); the old file gets a final `cost-state` |
| In-session `/resume <id>` | `sessionId` changes | the target file grows |
| `/compact` | unchanged | same file: `derived-from` `via: "compact"`, `compact_boundary`, an `isCompactSummary` user record, re-attached context. Nothing removed |
| `-p` run | written too (`kind: "interactive"`, `entrypoint: "sdk-cli"`), removed at exit | created when the prompt is processed (about 4 s after launch) |
| Clean exit or ConPTY close (exit code 0 or 129) | deleted | final records |
| `TerminateProcess` | **left behind** (with its `.key`), cleared later by Claude | ends wherever the process stopped |
| Exit from a `--worktree` session, "Keep worktree" | deleted | **moved** (same inode) from the worktree's project folder to the main checkout's, with its `subagents/`; `relocated` and `worktree-state: null` appended |

## 5. Linking scenarios

| Scenario | Pid file | Transcript-folder watching |
|---|---|---|
| One tab | right | right only after filtering: the first new file in the folder after spawn was the plugin's (created 1.3 s before Claude's own) |
| **Two tabs started 62 ms apart in one folder** | right: two files, two PIDs, two ids | no file until each tab is prompted; then ambiguous unless the first prompts differ |
| `/clear` | new id within 1 s | a new file appears; must be tied to the tab by the `derived-from` link |
| In-session `/resume`, `/branch` | new id | no new file (`/resume`) or one (`/branch`) |
| `claude --resume <id>`, `--continue` | the resumed id | no new file; an old file grows |
| `--fork-session` | the new id from the start | a new file |
| `--session-id <uuid>` | that id | a file of that name. Not usable for linking: it is an added flag |
| Resume from another cwd | the id, `cwd` = the new folder | the file is in **another** folder |
| `--worktree` | `cwd` = the worktree path | the worktree's folder, until exit moves it |
| Compaction | unchanged | unchanged |
| Started before Kaava (a session in another terminal) | listed, but not Kaava's child: show as "running elsewhere", never attach | — |
| Hard kill, then a new process reuses the PID | rejected: `procStart` differs | — |

**On this machine the folder is noisy.** The episodic-memory plugin runs Agent SDK sessions (bundled Claude Code 2.0.77) in the session's folder, and writes their transcripts into the same project folder: 291 UUID-named and 883 `agent-*` files in the scratch folders during these tests, against 8 written by the tests themselves. They differ from a tab's transcript by `version` (2.0.77), a missing `entrypoint`, a first record `queue-operation`, and, in the case below, `-p` behaviour.

## 6. `--resume`, `--continue`, `--session-id`, `--fork-session`

| Command | File | Screen | Notes |
|---|---|---|---|
| `claude --resume <id>`, same cwd (P5) | **appends to `<id>.jsonl`**; first adds `derived-from` and metadata | banner, then the whole conversation redrawn (prompts, replies, tool calls; the alternate screen under the user's `tui: fullscreen`), empty prompt, title `✳ <topic>`; permission mode restored (auto) | the interrupted `ping`: "No result recorded for 1 call / ⎿ $ ping -n 30 127.0.0.1 / ⎿ Interrupted · What should Claude do instead?" |
| `claude -p --resume <id>` from another folder (P9) | appends to the **original** file in the original folder | — | later records carry the new `cwd`. The docs: resume by id searches "the current project directory and its git worktrees", then "every other project" |
| `claude -p --continue` (P6) | **continued the plugin's SDK session** (the most recent in the folder) and appended to it | — | documented: "`claude -p --continue` … includes `-p`, SDK, and `/loop` sessions" |
| `claude --continue` (interactive) | the tab's own last session (P13's), skipping the SDK sessions | conversation redrawn | documented: interactive `--continue` leaves `-p` and SDK sessions out |
| `--resume <id> --fork-session` (P7) | **a new file**, new id; the history copied with the same `uuid`s and the new `sessionId`; `derived-from` lists `clear` then `fork`; the original is untouched | — | the pid file had the new id from the start |
| `--session-id <uuid>` (P8) | `<uuid>.jsonl` | — | an added flag: not for linking |
| `--resume` of a worktree session from the main checkout, after "Keep worktree" | the moved file, in the main checkout's folder | conversation, starting at "✻ Conversation compacted (ctrl+o for the summary)" | the session resumed in the main checkout (its `worktree-state` was null) |
| **Two `--resume <id>` at once** | both processes register the same `sessionId` | both open normally; the second only warns that Remote Control is held by the other | documented: "both write to one transcript … messages from one of them can be missing" |

**What is lost on resume** (observed, and documented in "What a resumed session restores"):
- the tool call in flight: never rerun; Claude adds a `tool_result` with `is_error: true`, `toolDenialKind: "interrupted"` and "[Tool call interrupted: the session ended before this call's result was recorded, so its outcome is unknown. …]", then an assistant "No response requested.", stamped at the resume;
- background Bash and monitor tasks, background subagents and workflows: shown as not finished, not restarted; in-process teammates are not restored (agent teams limitation);
- flags not restored: `--mcp-config`, `--plugin-dir`, `--add-dir`, `--settings`, tool lists (none apply to Kaava's plain `claude`);
- the old screen: Claude redraws the conversation, not the terminal as it was.

**Compaction** shows as `system` / `compact_boundary` (`parentUuid: null`, `logicalParentUuid` = the last record before it, `compactMetadata.trigger` `manual` or `auto`, `preTokens` 60 292 → `postTokens` 15 813 here), then a `user` record with `isCompactSummary: true` and `isVisibleInTranscriptOnly: true` holding the summary, then re-attached files and context. The records before the boundary stay in the file. On resume, Claude loads from the last boundary.

**What the user sees when they press Resume.** Kaava opens a fresh tab in the session's folder and runs `claude --resume <id>`. Within a few seconds Claude draws its banner and the conversation as it left it, scrolled to the end, with an empty prompt; the tab title comes back (`✳ Ping 127.0.0.1 output`). If a tool was running, the last rows say it was interrupted and ask what to do instead. Two prompts can appear first: the trust dialog (only if the folder spelling differs) and the documented "Resume this conversation?" dialog for a long conversation after a long break. Both hide the cursor, so the status model shows "needs you". The old tab's last screen is Kaava's to show: keep it as a read-only "before" view next to the new tab, because Claude's fullscreen renderer can't have it prepended.

**Before running Resume, Kaava checks:**
1. a transcript exists for the id (else "Nothing to resume: this session never got a prompt");
2. **no live process holds the id** (pid files plus the liveness check). If one does: switch to that tab, or offer "Fork instead" (`--resume <id> --fork-session`);
3. the cwd: the last `relocated.relocatedCwd`, else the pid file's last `cwd`, else the tab's spawn cwd; spelled exactly as recorded; and it still exists (if not, warn: Claude resumes in the current folder).

## 7. The recovery brief

**Read the tail, index as you go.** Transcripts here reach 364 MB (median 23 KB, 90th percentile 0.1 MB). A cold read of the last 4 MB of the largest one parsed in 13 ms; a full pass that parses only the `tool_use` lines took 0.54 s in Python. So: the brief reads backwards in 4 MB steps until it has what it needs; the "files touched" list comes from an index the Spy keeps while it tails live sessions (persisted per session), with a background full pass for sessions Kaava never tailed.

| Brief item | Rule |
|---|---|
| **Last user prompt** | the last `user` record with `isSidechain` false, not `isMeta`, not `isCompactSummary`, no `toolUseResult`, whose content is a string or `text` blocks not starting with `<command-name>`, `<local-command`, `<task-notification>`, `<system-reminder>`. A `/command` is shown as the command. `last-prompt` is a fallback only |
| **Last assistant text** | the last `assistant` record (not sidechain) with a `text` block |
| **Tool call in flight** | `tool_use` blocks with no `tool_result` of the same `tool_use_id` later in the main chain. If the process is alive: pid `status: waiting` means "waiting on permission/answer", `busy` means running. If it is dead: "interrupted: outcome unknown", with the tool name and input (command, file path). After a resume, a `tool_result` with `toolDenialKind: "interrupted"` marks the same thing |
| **Files touched** | `file_path` of `Write`, `Edit`, `MultiEdit`, `NotebookEdit` calls, plus `file-history-delta.trackingPath`. Files changed by shell commands don't show: **git is the truth** |
| **Subagents and background work** | `Agent` calls whose result has `status: "async_launched"` and no later `<task-notification>` with that id, or a `.meta.json` without `finished: true`: "was still running, lost" |
| **Todos / plan** | the latest `TodoWrite` input or `task_status` attachment if any. Rare here (2 `TodoWrite` calls across all the user's transcripts; this session had no todo tool), so it is optional |
| **Compaction** | if a `compact_boundary` exists, say "compacted at <time> (<trigger>)", and read the summary record for context |
| **Git** | from Kaava, not the transcript: branch now and at spawn, `git log <spawnHEAD>..HEAD`, `git diff --stat <spawnHEAD>` and `git status --porcelain`, through the read-only wrapper. For a `--worktree` session the base is `worktree-state.originalHeadCommit`. Each record's `gitBranch` gives the branch over time (`HEAD` outside a repo) |
| **Last output** | Kaava's engine snapshot of the tab (the persistence step), not the transcript |

**Damaged or missing data:**
- **Torn last line** (a crash mid-write): a final line without `\n` is not parsed; if the file grows later, re-read from its start. A line in the middle that doesn't parse is skipped and counted.
- **Compacted:** nothing is lost from the file; read past the boundary if the item isn't after it.
- **File moved or not where expected:** search by id (linker step 4).
- **Missing** (never prompted, swept after `cleanupPeriodDays` (30 days by default), or `CLAUDE_CODE_SKIP_PROMPT_HISTORY` set): the brief has the git section, the last screen and the id, and says no conversation was saved.
- **Unknown record types or fields:** ignored. A brief item that can't be found is left out, never guessed.

## 8. The Spy, briefly

- **Lead and subagents:** the lead's transcript has the `Agent` call (`input.description`, `subagent_type`, `prompt`), its result (`agentId`, `status`, `outputFile`), and the completion as a `user` `<task-notification>` with the `task-id`. The subagent's own file is `<session>/subagents/agent-<agentId>.jsonl` (`isSidechain: true`, `agentId` on every record), with `agent-<agentId>.meta.json`: `agentType`, `description`, `toolUseId` (the link to the lead's call), `spawnDepth`, `parentAgentId` (nested), `model`, `isFork`, `worktreePath` / `worktreeBranch` (isolated subagents), and `finished`.
- **Teammates** (agent teams, experimental, disabled here): team config in `~/.claude/teams/session-<first 8 of id>/config.json` with a `members` array, task list in `~/.claude/tasks/<team>/`, mailboxes in `inboxes/<name>.json` (documented). Not exercised here: a later step should record one.
- **Progress for the rail:** the pid file's `status` and `waitingFor` (no transcript parsing), plus the last tool name from the tail.
- **Cost:** one directory watcher on `sessions/`, and one on each linked session's folder (the transcript and its `subagents/`), tailing by offset. No polling.

## 9. Versions: documented vs observed

| Fact | Status |
|---|---|
| Transcript path and folder rule, the 200-character hash | documented ([sessions](https://code.claude.com/docs/en/sessions)); exact rule from the code; matched |
| "The entry format is internal to Claude Code and changes between versions" | documented warning |
| `sessions/` "holds one small file per running session, used to detect concurrent sessions and crashes … removes each file when its session exits and clears crash leftovers on the next launch" | documented ([.claude directory](https://code.claude.com/docs/en/claude-directory)); the file's fields are not |
| `claude agents --json`: `pid`, `sessionId`, `cwd`, `kind`, `status` (`busy`, `waiting`, `idle`), `waitingFor` | documented as "the supported way to read session state from outside Claude Code" ([agent view](https://code.claude.com/docs/en/agent-view)) |
| Resume restores and loses (in-flight calls not rerun, background work noted, flags not restored), concurrent resume, `--continue` and `-p --continue` scope, fork | documented; observed the same |
| Every record type and field in section 3, `derived-from`, `relocated`, `worktree-state`, the pid file's fields, the transcript move on worktree exit | observed on 2.1.330 only |

**Pin and fail safe:**
- Pin the fixtures (`crates/kaava-supervisor/tests/fixtures/claude-sessions/`) to 2.1.330 and record the version in the fixture README, as the signals fixtures do. After a Claude Code update, re-record a short run (one prompt, `/clear`, one resume) and diff the record types.
- The linker accepts a pid file only if it parses, `pid` and `procStart` match the child, and `sessionId` is a UUID. It accepts a transcript only if its records carry that `sessionId`. Anything else leaves the tab **"not linked"**: no Resume button with a guessed id. Instead the button becomes "Choose conversation…", which opens `claude --resume` (Claude's own picker) in a fresh tab in the same folder: user-initiated, documented, parity-safe.
- If the pid file disappears from a future version, fall back to `claude agents --json --cwd <cwd>` once per tab start (documented interface), then to the filtered folder watch with the first-prompt match.
- The brief's parser ignores unknown types and fields and reports what it couldn't read; it never fails the whole brief.
- Log the Claude Code version seen in each pid file; show "untested Claude Code version" in diagnostics only.

## Decisions for the user

1. **The linker's source.** Recommended: read `~/.claude/sessions/<pid>.json` (undocumented format, documented purpose; exact, cheap, live), with `claude agents --json` as the documented fallback. Alternative: use only `claude agents --json`, which means one extra Claude process per check. **Recommendation: the pid file, with the fallback.**
2. **Where the Resume button's cwd comes from** when the session moved (`/cd`, worktree exit, resume from another folder). Recommended: the latest place Claude recorded (`relocated`, then the pid file's `cwd`), else the tab's spawn folder. Alternative: always the spawn folder. **Recommendation: the latest recorded place**, shown in the confirmation.
3. **Resume when the conversation is open elsewhere** (another Kaava tab or another terminal). Recommended: never start a second writer. Switch to the Kaava tab, or offer "Fork instead"; for a session outside Kaava, explain and offer fork. **Recommendation: block and offer fork.**
4. **Showing the old screen.** Claude redraws the conversation, not the old terminal. Recommended: keep the closed tab's last screen as a read-only "before" view beside the resumed tab until dismissed. **Recommendation: yes, dismissable.**
5. **The plugin's effect on `-p --continue`.** On this machine `claude -p --continue` continues the episodic-memory plugin's background summarizer sessions, not the user's (interactive `--continue` is fine). This is the user's own tooling, not Kaava's; Kaava's Resume always passes an explicit id. **Recommendation: Kaava never uses `--continue`; the user may want to know this for their own scripts.**
6. **Transcript content on disk.** Kaava reads transcripts but should not copy their content into its own store beyond the brief's few lines (prompt, reply excerpt, tool name and input), and those go under the persistence doc's secrets rules. **Recommendation: store ids, offsets and the short brief only.**
7. **Row 17 (isolate a running session)**, from the repo-safety doc: `--resume <id> --fork-session` from the new worktree carries the full conversation into a new session id and leaves the original intact (fork tested here in the same folder; resume by id from another folder tested with `-p`; the docs say the fork "starts in the directory you launched Claude from"). **Recommendation: use it for "Isolate this session"**, with the uncommitted-edit patch flow from the repo-safety doc. `/cd` and `EnterWorktree` were not tested.

## Surprises

- **The per-process file exists and is exact.** `sessions/<pid>.json` turns linking from a heuristic into a lookup, and its `status` / `waitingFor` is a second "needs you" signal that agrees with the terminal-signals rule.
- **Another program writes into the tab's transcript folder.** The episodic-memory plugin's SDK sessions (Claude Code 2.0.77) create a new transcript every few seconds after each session event, in the same folder. A folder watcher would have linked the wrong file on the first try, and `claude -p --continue` continued the plugin's session.
- **Claude moves the transcript** when a worktree session exits (from the worktree's folder to the main checkout's), and resume by id from another folder writes into the original folder with the new cwd in the records. Paths are not stable; ids are.
- **No transcript until the first prompt.** An opened-but-unused session can't be resumed.
- **Two processes can resume one session at once**, and both write to the same file.
- **A hard-killed process leaves its pid file** for about two minutes; only `procStart` tells it from a live one.
- **The trust check is case-sensitive** while the folder lookup is not.
- **Transcripts are large:** each prompt stores the system prompt and tool lists (`api-request-blob`), so a one-word answer costs 365 KB and the largest transcript here is 364 MB.
- **Splitting on universal newlines breaks parsing** (U+2028 inside strings).

## Appendix: the fixtures

`crates/kaava-supervisor/tests/fixtures/claude-sessions/` (49 KB): cleaned copies of the scratch transcripts (in flight, resumed, forked, worktree with subagent, compaction and relocation, permission denied, a torn tail, the plugin's noise), one pid file, and the folder-name test vectors. The README there lists what was dropped and replaced. Home paths are `C:\Users\USER`.

## Sources

- Claude Code docs: [sessions](https://code.claude.com/docs/en/sessions) (resume, `--continue` scope, what resume restores, concurrent resume, transcript location and folder rule, `CLAUDE_CODE_PROJECT_DIR_NAME`), [.claude directory](https://code.claude.com/docs/en/claude-directory) (`sessions/`, retention, subagent and tool-result folders), [agent view](https://code.claude.com/docs/en/agent-view) (`claude agents --json` fields), [agent teams](https://code.claude.com/docs/en/agent-teams) (teams and tasks on disk, resume limits), [worktrees](https://code.claude.com/docs/en/worktrees).
- Claude Code 2.1.330's bundled source in `claude.exe`: the folder-name function, the `concurrentSessions` pid-file writer (`sessionId` rewritten on session switch, `cwd` on directory change, deleted on exit), the status map (`running` → `busy`, `requires_action` → `waiting`, `idle` → `idle`).
- Earlier Kaava research: `docs/research/2026-11-24-claude-terminal-signals.md`, `docs/research/2026-11-24-repo-safety.md`.

## Appendix: Spy shapes, 2026-11-26

For the Spy plan's Task 1 (`docs/plans/2026-11-26-agent-spy-status-bar.md`, human checkpoint H1, approved): **structure only**, read-only, from the user's existing transcripts (4 154 `.jsonl` files up to 64 MiB, 23 larger skipped; versions 2.0.77 to 2.1.330) and 519 subagent meta files. Two throwaway scripts (in the session scratchpad, not committed) printed only key names, JSON types, counts and enum-like values (`^[a-z][a-z_]{0,23}$`); a key seen in fewer than 3 files was counted, not named. No content, path, prompt or output was copied; the fixtures below are synthetic, written from the field names with made-up values. No Claude run.

**A finished shell call** (`Bash`, `PowerShell`; 31 143 results):
- The `tool_result` block always has `type`, `tool_use_id`, `is_error` (a bool, never absent) and `content` (always a string).
- **No exit code field anywhere.** `toolUseResult`, when an object (27 792), has `stdout`, `stderr`, `interrupted`, `isImage`, `noOutputExpected`, and sometimes `returnCodeInterpretation` (a string), `backgroundTaskId`, `timedOutAfterMs`, `persistedOutputPath` and `persistedOutputSize`; it is a **string** in 1 070 results and null in 2 281.
- `is_error: true` on 1 149. The content holds an `Exit code N` line on 725 of those and on only 6 results with `is_error: false`. So: **failed = `is_error: true`**; the code, when wanted, is the content's `Exit code N` line; no signal means "finished", never "passed" (as the plan's Task 11 says).
- **Long output spills** to `<session>/tool-results/<tool_use_id>.txt`: the content is then a `<persisted-output>` block naming the file (169), and `toolUseResult` has `persistedOutputPath` and `persistedOutputSize` (155).

**A background task's end** (`<task-notification>`, 2 068 records):
- Its tags: `task-id`, `summary` (always), `status` and `output-file` (1 928), `tool-use-id` (1 794), and sometimes `result`, `usage`, `note`, `event`, `worktree`.
- **`status`: `completed` (1 823), `failed` (85), `killed` (20)**, or no status tag (140). The Spy reads `killed` as Failed (the task did not complete), no status as Done, anything else as Unknown.
- **Where it is a real end:** a `user` record whose `message.content` starts with it (261, as in the 2026-11-25 fixture); an `attachment` with `attachment.type: "queued_command"` whose `attachment.prompt` starts with it (1 219, the usual way now); and the `queue-operation` `enqueue` before it (its `content` starts with it). Everywhere else it is only quoted: in tool inputs and outputs, text blocks, `api-request*` records (whose `type` key is always in the first 100 bytes) and `rendered` copies. The Spy reads only the three.
- Background shells end the same way, so a notification alone never makes a child.

**A foreground subagent's result** (9 of 233 `Agent` results; 186 were `async_launched`): `toolUseResult` has `status: "completed"`, `agentId`, `agentType`, `prompt`, `content` (blocks), `totalDurationMs`, `totalTokens`, `totalToolUseCount`, `usage`, `resolvedModel`, `canContinueAgent`; `isAsync` is null; the block has no `is_error` (2 errors had a string `toolUseResult`). The call's input may carry `run_in_background` (a bool or a string) and `isolation`.

**Meta files:** `agentType`, `description`, `requestShape` (`background` 510, `foreground` 9), `requestNonInteractive`, `spawnDepth` always; `toolUseId` (516); `finished` is `true` (512) or absent (7), never `false`; `model` only when asked for (142), else `pickedEffortModel` (439); `parentAgentId` (41); `worktreePath`, `worktreeBranch` (34), `spawnedWithWorktree`, `inheritedWorktreePath`; `isFork` (18), `name` (3).

**Task lists:** `TodoWrite` 2 calls in all (`todos[].status`: `pending`, `in_progress`, `completed`); **no `TaskCreate` or `TaskUpdate` call anywhere** (`TaskStop` 157, `TaskOutput` 2), so the Spy's plan comes from `TodoWrite` only, and the task tools wait for a recorded shape.

**Fixtures** (`crates/kaava-supervisor/tests/fixtures/claude-sessions/`, synthetic): `bash-result-ok.jsonl`, `bash-result-failed.jsonl`, `subagent-foreground.jsonl`, listed in its README.

## Appendix: Usage shapes, 2026-11-26

For the quota forecaster's Task 1 (`docs/plans/2026-11-27-quota-forecaster.md`, human checkpoint H-U1, approved): **structure only**, read-only, from the user's existing transcripts: 4 166 `.jsonl` files up to 64 MiB (23 larger skipped).

**Method.** Three throwaway scripts (in the session scratchpad, not committed) opened each file for reading only, with every share flag, and closed it after one read. They printed only:
- key names, JSON types and counts (a key seen in fewer than 3 files was counted, not named);
- the values of a fixed list of enum keys (`type`, `subtype`, `error`, `status`, `stop_reason`, `entrypoint`, `service_tier`, `speed`, `inference_geo`, and the rate-limit info's `rateLimitType`, `overageStatus` and `overageDisabledReason`), only when they matched `^[a-z][a-z_]{0,31}$`;
- version strings, model ids matching `^claude-[a-z0-9-]+$` or `<synthetic>`, HTTP status codes, and the digit count of one timestamp field.

Whether two records' `usage` were equal was computed inside the script; only the count was printed. **No message text, path, project name, id, token count or other value was copied**, and no API-error message text was read at all. No Claude run. The fixtures are synthetic.

**Versions seen:** 2.0.77 (a plugin's bundled SDK), 2.1.306, 2.1.311, 2.1.318, 2.1.322, 2.1.325, 2.1.326, 2.1.330.

**The usage record** is an `assistant` record's `message.usage` (101 493 records in 3 078 files; no other record type has one):
- **Always:** `input_tokens`, `output_tokens`, `cache_creation_input_tokens`, `cache_read_input_tokens` (ints); `cache_creation` with `ephemeral_5m_input_tokens` and `ephemeral_1h_input_tokens` (ints); `service_tier` (`standard`), `speed` (`standard`), `inference_geo` (`global`; `not_available` on 2.0.77).
- **2.1.x adds:** `server_tool_use` (`web_search_requests`, `web_fetch_requests`); `iterations` (an array of `{type: "message", input_tokens, output_tokens, cache_read_input_tokens, cache_creation_input_tokens, cache_creation}`); `output_tokens_details.thinking_tokens`; and `fallback_credit` (always null here; its meaning can't be told from structure).
- **`message.model`:** `claude-opus-5-5` (88 191), `claude-fable-5-2` (10 459), `claude-haiku-4-5-20251001` (1 628), `claude-opus-4-5-20251101` (1 129), `claude-haiku-5-5` (67), `claude-sonnet-5-5` (17), `<synthetic>` (2). The 4.5 models carry a date suffix, so a price table must match ids with it.
- The record also has `requestId` and, on 2.1.x, `apiBlockIndex` (an int; by its name, the content block's index).

**One message, several records.** Records per `message.id` within a file: 1 (12 477 messages), 2 (24 908), 3 (7 635), 4 (1 975), 5 to 8 (1 354), 9 or more (71).
- **Every group has one `requestId`** (48 420 of 48 420).
- The `usage` is **identical across a group** in 35 676 multi-record groups. It differs in 267, and then **only in `output_tokens`** (and in `output_tokens_details`, `iterations` and `server_tool_use` in 88 of them). There it **grows record by record: the last record has the largest count** in all 267.
- So a message is counted once, by `message.id` (with `requestId`), with its largest `output_tokens`. Summing every record would count most messages 2 to 9 times.
- `requestId` is on 101 487 of 101 493 usage records. It is missing on 4 (2.0.77) and on 2 `<synthetic>` messages (2.1.330, zero usage).

**Subagents' usage** lives in their own files, `<session>/subagents/agent-<id>.jsonl`: 80 986 usage records in 519 files, more than the main files' 18 524.
- The same `usage` shape, with `isSidechain: true`, `agentId`, `entrypoint: "cli"`, the parent's `sessionId`, and `attributionAgent` (a string; its meaning can't be told from structure).
- In 2.0.77's layout they are inline in the same file (`isSidechain: true` with `agentId`: 1 820 of its 2 755 usage records).

**Background (SDK) use:** `entrypoint` on usage records is `cli` (96 755), `sdk-ts` (1 678, 2.1.325), `sdk-cli` (305, 2.1.325 to 2.1.330), or absent (2 755, all 2.0.77). SDK records also carry `madeBy` (a string; meaning not checked).

**A limit hit.** `isApiErrorMessage: true` is on 5 records, in 2.1.322 to 2.1.326 files (none in 2.1.330's yet):
- Each is an `assistant` record with **`error`**: `rate_limit` (2), `authentication_failed` (2) or `server_error` (1).
- Its `message`: `model` `<synthetic>`, `stop_reason` `stop_sequence`, one `text` block, `usage` all zero (with `service_tier`, `speed`, `inference_geo`, `iterations` and `output_tokens_details` null). `requestId` is on 2 of 5.
- `isSidechain: true` on 3: **a subagent can hit the limit** (1 of the 2 rate limits was in a subagent file).
- **`error: "rate_limit"` records** also have:
  - `apiErrorStatus: 429`, `apiError` (a string, not read), `apiErrorType` (`rate_limit_error`, or absent);
  - **`apiErrorParams.rate_limit_info`**: `status` (`rejected`), **`rateLimitType`** (`seven_day_overage_included` in both), **`resetsAt`** (an int of 10 digits: **Unix epoch seconds**), `isUsingOverage` (bool), `overageStatus` (`rejected`), `overageDisabledReason` (`out_of_credits`);
  - in one of them, also **`quotaLimits`**, with the same keys plus `unifiedRateLimitFallbackAvailable` (bool) and `upgradePaths` (strings).
- **The marker is a field, not wording:** `isApiErrorMessage: true` with `error: "rate_limit"`. The window is in `rateLimitType` and the reset time in `resetsAt`, so nothing has to be read from the message text.
- **Not known from structure:** only weekly hits were found (`seven_day_overage_included`), so **the 5-hour window's `rateLimitType` name is unconfirmed** (`five_hour` would be a guess). What the `overage*` fields mean isn't clear either.

**`cost-state`** (140 records, 74 files): `sessionId`, `startTime`, `totalCostUSD`, `totalAPIDuration`, `totalAPIDurationWithoutRetries`, `totalDuration`, `totalToolDuration`, `totalLinesAdded`, `totalLinesRemoved`, `hasUnknownModelCost` (bool), and `modelUsage`, keyed by model id: `{inputTokens, outputTokens, cacheReadInputTokens, cacheCreationInputTokens, cacheCreationEphemeral5mInputTokens, cacheCreationEphemeral1hInputTokens, thinkingTokens, webSearchRequests, costUSD}`. They look like a session's running totals (the `/cost` figures). The forecaster doesn't need them: it counts per message.

**`system` / `api_retry`:** none found.

**What follows for the plan:**
- **Task 2's dedupe:** by `message.id` and `requestId`, within a session and its subagents' files, keeping the largest `output_tokens` among a message's records.
- **QF5's learned ceiling has a real source:** a hit names its window and its reset. A weekly hit is never taken as a 5-hour ceiling. Until a 5-hour hit has been seen, a hit teaches a 5-hour ceiling only if its `rateLimitType` names that window plainly. Otherwise the hit still shows ("Limit reached · resets …"), but teaches no ceiling.
- **Same unit:** the status line's `resets_at` and the hit's `resetsAt` are both epoch seconds.

**Fixtures** (`crates/kaava-supervisor/tests/fixtures/claude-sessions/`, synthetic, in compact JSON as Claude Code writes it): `usage-split-records.jsonl`, `usage-subagent.jsonl`, `limit-hit.jsonl`, `sdk-background-usage.jsonl`, `sdk-background-usage-2.0.77.jsonl`. Their expected totals are in the README there.