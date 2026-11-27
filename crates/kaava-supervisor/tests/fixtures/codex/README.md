# Codex fixtures (synthetic)

**Nothing here was recorded.** The Codex recording H-P1 (the adapters plan, Task C0) has not happened, and no Codex CLI was installed or run to write these. Every value is invented. Every field follows Codex's public source, read at one commit:

- **openai/codex `57b493a648aa44547f5debf6e3344fcd2b2af529`** (main, 2026-11-27).
- Below, `B` is `https://github.com/openai/codex/blob/57b493a648aa44547f5debf6e3344fcd2b2af529/`.

Every row is marked **verify with H-P1**.

The files are named `.rollout`, not `.jsonl`: `tests/agents_record_compat.rs` reads every `.jsonl` under `tests/fixtures/` with Claude's parser. Tests that need a real rollout name copy their lines into a scratch home as `rollout-<time>-<id>.jsonl`.

- `legacy.rollout`: a session in the "legacy" history mode, with `user_message` events.
- `paginated.rollout`: one in the "paginated" mode, with `item_completed` `UserMessage` items.

## Where a rollout is

| Fact | Source | Status |
|---|---|---|
| `<CODEX_HOME>\sessions\YYYY\MM\DD\` | `B/codex-rs/rollout/src/recorder.rs#L1668-L1690` (`precompute_new_rollout_path`); `B/codex-rs/rollout/src/lib.rs#L88-L89` (`SESSIONS_SUBDIR = "sessions"`) | verify with H-P1 |
| The date and time in the path are **local** (`OffsetDateTime::now_local()`), fixed when the session starts | `recorder.rs#L1668-L1690`, `#L939-L940` | verify with H-P1 |
| The name is `rollout-[year]-[month]-[day]T[hour]-[minute]-[second]-<thread id>.jsonl`; a thread reverted in place adds `_<rollout id>` | `B/codex-rs/rollout/src/rollout_file_name.rs#L62-L74`; `recorder.rs#L95-L101` | verify with H-P1 |
| Files older than 7 days are recompressed to `.jsonl.zst`, and decompressed before an append | `B/codex-rs/rollout/src/compression.rs#L26`, `#L114-L125`, `#L371` | verify with H-P1 |
| The file is made only once there is something to keep (`deferred_creation: true`) | `recorder.rs#L989`, `#L1085-L1089` | verify with H-P1 |
| A resume appends to the same file, with no second `session_meta`; a fork writes a new file | `recorder.rs#L1001-L1011` | verify with H-P1 |
| `CODEX_HOME`, if set and not empty, must exist; empty counts as unset; the default is `~/.codex` | `B/codex-rs/utils/home-dir/src/lib.rs#L5-L62` | verify with H-P1 |
| No file maps a process to its session. `session_index.jsonl` holds names only; `thread-writer-locks/<id>.lock` is an empty OS-locked file, which Kaava never opens | `B/codex-rs/rollout/src/session_index.rs#L23-L31`; `B/codex-rs/rollout/src/writer_lock.rs#L20-L21` | verify with H-P1 |

## A line

| Field | Source | Status |
|---|---|---|
| `{"timestamp", "ordinal"?, "type", "payload"}`, `type` in snake_case | `B/codex-rs/history/src/lib.rs#L667-L678` (`RolloutLine`); `B/codex-rs/history/src/rollout_payload.rs#L48-L95` (`RolloutItemWire`) | verify with H-P1 |
| `timestamp`: UTC, `[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z` | `recorder.rs#L2066-L2094` | verify with H-P1 |
| One `serde_json::to_string` plus `\n` per line, flushed per line | `recorder.rs#L2095-L2101` | verify with H-P1 |

## `session_meta` (the first line)

| Field | Source | Status |
|---|---|---|
| `id` (the thread id: a hyphenated UUID, v7), `session_id`, `timestamp`, `cwd`, `originator`, `cli_version`, `source`, `model_provider`, `base_instructions`, `history_mode`; `forked_from_id`, `parent_thread_id` when set | `B/codex-rs/protocol/src/protocol.rs#L3550-L3631` (`SessionMeta`); `#L3670-L3705` (`SessionMetaLine`); `B/codex-rs/protocol/src/thread_id.rs#L82-L100` | verify with H-P1 |
| `source` is `cli` for the TUI (lowercase); a subagent's is an object | `protocol.rs#L3249-L3263` (`SessionSource`) | verify with H-P1 |
| `git`: `commit_hash`, `branch`, `repository_url`, each optional | `protocol.rs#L3914-L3930` | verify with H-P1 |
| `history_mode`: `legacy` or `paginated` | `protocol.rs#L952-L959`; `B/codex-rs/app-server/src/request_processors/thread_processor.rs#L1643-L1646` | verify with H-P1 |
| **How `cwd` is spelled on Windows** (as typed, canonical, or `\\?\`-prefixed): not in the source read. Kaava compares folders without case, prefix or trailing `\` | — | **verify with H-P1** |

## Records the Spy's parser reads (`agents::codex::records`)

| Record | Source | Status |
|---|---|---|
| `turn_context` `payload.cwd` | `protocol.rs#L3730-L3744` (`TurnContextItem`) | verify with H-P1 |
| `response_item` `function_call` `{name, arguments (a JSON string), call_id}` | `B/codex-rs/protocol/src/models.rs#L1218-L1244` | verify with H-P1 |
| The shell tool is `exec_command`, its arguments `cmd` (a string) and `workdir`; older names `shell`, `shell_command`, `local_shell` | `B/codex-rs/core/src/tools/handlers/shell_spec.rs#L9-L95`; `B/codex-rs/core/src/tools/handlers/unified_exec.rs#L66-L97`; `B/codex-rs/rollout-trace/src/tool_dispatch.rs#L236` | verify with H-P1 |
| The older tools' argument shapes: **not found** at this commit, so they get no target | — | verify with H-P1 |
| `local_shell_call` `{call_id, status, action: {type: "exec", command: [..], working_directory}}` | `models.rs#L1201-L1217`, `#L2174-L2195` | verify with H-P1 |
| `function_call_output` / `custom_tool_call_output` `{call_id, output}`; `output` is a string or an array of content items; no success field is written | `models.rs#L1269-L1330`, `#L2357-L2462` | verify with H-P1 |
| `apply_patch` is a freeform tool: `custom_tool_call` `{name: "apply_patch", input: <the patch>, call_id}` | `B/codex-rs/core/src/tools/handlers/apply_patch_spec.rs#L18-L27`; `B/codex-rs/core/src/tools/handlers/apply_patch.rs#L318-L322` | verify with H-P1 |
| The patch's file lines: `*** Add File: `, `*** Update File: `, `*** Delete File: `, `*** Move to: ` | `B/codex-rs/core/assets/tools/apply_patch.lark#L1-L19`; `B/codex-rs/apply-patch/src/parser.rs#L37-L45` | verify with H-P1 |
| `event_msg` `user_message` `{message, images?, local_images, text_elements}` (no `kind`) | `protocol.rs#L2911-L2970` | verify with H-P1 |
| `event_msg` `item_completed` `{thread_id, turn_id, item}`; `item.type` is PascalCase (`UserMessage`); its `content` holds `UserInput`s, snake_case tagged (`text`, `local_image`, …) | `protocol.rs#L2222-L2231`; `B/codex-rs/protocol/src/items.rs#L57-L101`; `B/codex-rs/protocol/src/user_input.rs#L14-L42` | verify with H-P1 |
| What is kept: `token_count`, `task_started`, `task_complete`, `turn_aborted` always; `user_message`, `agent_message` only in legacy mode; `item_completed` (every item) in paginated mode | `B/codex-rs/rollout/src/policy.rs#L84-L106`, `#L133-L290` | verify with H-P1 |
| `task_started` / `task_complete` (aliases `turn_started` / `turn_complete`); `turn_aborted` `reason` in snake_case | `protocol.rs#L1592-L1602`, `#L2471-L2525`, `#L4722-L4756` | verify with H-P1 |
| `compacted` | `rollout_payload.rs#L48-L95` | verify with H-P1 |

## Usage (`usage::codex`)

| Field | Source | Status |
|---|---|---|
| `token_count` `{info, rate_limits}`, each nullable | `protocol.rs#L2700-L2704` | verify with H-P1 |
| `info.total_token_usage` / `last_token_usage`: `input_tokens`, `cached_input_tokens`, `output_tokens`, `reasoning_output_tokens`, `total_tokens` | `protocol.rs#L2599-L2645` | verify with H-P1 |
| `rate_limits.primary` / `.secondary`: `used_percent` (a float that can pass 100), `window_minutes`, `resets_at` (Unix **seconds**); `plan_type` lowercase | `protocol.rs#L2706-L2766`; `B/codex-rs/protocol/src/account.rs#L9-L34` | verify with H-P1 |
| `resets_in_seconds` (older builds, per AC): **not found** at this commit | — | verify with H-P1 |

## The title (`agents::codex::adapter::phase`; `tests/fixtures/agent-phases/codex.json`)

| Fact | Source | Status |
|---|---|---|
| Default items `["activity", "thread-name", "project-name"]`. The docs still say `["spinner", "project"]`; `spinner` and `project` are aliases | `B/codex-rs/tui/src/chatwidget/status_surfaces.rs#L26-L43`; `B/codex-rs/tui/src/bottom_pane/title_setup.rs#L29-L89` | verify with H-P1 |
| Spinner frames `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`, every 100 ms, only while a task runs or MCP starts, and only with animations on | `status_surfaces.rs#L26-L43`, `#L1047-L1087` | verify with H-P1 |
| Idle: the spinner segment is left out (no idle glyph); `●` while the microphone listens | `status_surfaces.rs#L1047-L1087` | verify with H-P1 |
| Waiting on the user: `[ ! ] Action Required`, blinking with `[ . ] Action Required` every 1 s, then a bar and the other items | `status_surfaces.rs#L26-L43`, `#L346-L398`; `B/codex-rs/tui/src/bottom_pane/action_required_title.rs#L5-L25` | verify with H-P1 |
| One space after the spinner, a space, a bar and a space between other items | `title_setup.rs#L183-L193` | verify with H-P1 |
| Set with OSC 0, ended by BEL | `B/codex-rs/tui/src/terminal_title.rs#L97-L103` | verify with H-P1 |
| The cursor during an approval, bracketed paste, OSC 7501 or OSC 9 sent unasked: **not read** | — | **verify with H-P1** |

## The CLI (`agents::codex::resume`, `worktree`; `agents::codex::resolve_codex`)

| Fact | Source | Status |
|---|---|---|
| `codex resume [SESSION_ID]` and `codex fork [SESSION_ID]`, the id a positional; with no id, a picker. Both also take a "most recent" flag and an "all folders" flag, which Kaava never builds | `B/codex-rs/cli/src/main.rs#L361-L385`, `#L423-L443` | verify with H-P1 |
| The worktree flag is a boolean (no name), not allowed with `resume`; the worktree goes under `<CODEX_HOME>\worktrees\<4 hex>\<repo>`. **Not built** (see `agents/codex/worktree.rs`) | `B/codex-rs/utils/cli/src/shared_options.rs#L70-L72`; `main.rs#L2341-L2382`; `B/codex-rs/worktree/src/settings.rs#L43-L51`; `B/codex-rs/worktree/src/paths.rs#L13-L29` | verify with H-P1 |
| npm's bin is `bin/codex.js`. It runs `vendor/<triple>/bin/codex.exe` from `@openai/codex-win32-x64` (or `-arm64`) as a child, with `CODEX_MANAGED_PACKAGE_ROOT` and `CODEX_MANAGED_BY_NPM=1` set. Codex reads these for its install method, so Kaava runs the launcher with node rather than the inner exe | `B/codex-cli/package.json#L6-L8`; `B/codex-cli/bin/codex.js#L17-L24`, `#L80-L97`, `#L200-L250`; `B/codex-rs/install-context/src/lib.rs#L120-L140` | **verify with H-P1** (where npm puts the shim and node on this PC) |
