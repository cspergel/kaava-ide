# R: agent CLIs and model providers (research, 2026-11-26)

This feeds `docs/plans/2026-11-27-agent-adapters-and-profiles.md` and the roadmap's "Later: every major agent CLI and model provider". It covers two questions. How does each major agent CLI signal its status, keep its sessions, resume, make worktrees, choose a provider, and run on Windows? And how is each provider chosen by environment variables, per CLI?

**Method:** public docs, the CLIs' public source on GitHub where the docs were silent, and Orca's public source, read on 2026-11-26. No CLI was installed or run, and nothing was downloaded. Tags:
- **[doc]**: the CLI's or provider's own documentation;
- **[src]**: the CLI's own public source;
- **[orca]**: read in Orca's source, which is good evidence of how a CLI behaves in practice;
- **[3p]**: a third-party write-up;
- **[unverified]**: inferred, or not confirmed this session.

Everything here is to be confirmed by a recording before an adapter relies on it, as the Claude signals research did for Claude Code.

**Kaava's rule, unchanged:** Kaava never writes an agent's config, hooks, plugins or `.env` files. Parity means **the CLI starts exactly as typed**, plus the environment of the launch profile the user chose. So hooks and config settings below are listed for completeness: Kaava can only *read* what a CLI does by default, or what the user turned on in their own config.

---

## 1. Findings at a glance

| CLI | Status signal Kaava can read (no config) | Transcripts | Resume a chosen session | Own worktrees | Windows | Provider by environment |
|---|---|---|---|---|---|---|
| **Claude Code** | title `◐`/`◑` working, `✳` idle; cursor hidden = waiting (recorded) | `~/.claude/projects/<folder>/<id>.jsonl`, pid file `sessions/<pid>.json` | `--resume <id>`, `--fork-session` | `--worktree <name>` | native | yes: `ANTHROPIC_*`, `CLAUDE_CODE_USE_BEDROCK` / `_VERTEX` / `_FOUNDRY`, but a settings `env` block wins (§3.1) |
| **Codex CLI** | title: spinner + project by default (`tui.terminal_title`); OSC 7501 since 0.163 [orca]; OSC 9 / BEL only if notifications are on | `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<ts>-<uuid>.jsonl`, `session_meta` holds id and `cwd` | `codex resume <id>`; `codex fork` | `--worktree` | native | partly: `CODEX_HOME`, `CODEX_OSS_BASE_URL` (only with `--oss`); `OPENAI_BASE_URL` does **not** redirect inference [src]; otherwise config or `-c` |
| **Gemini CLI** | title status glyphs by default (`ui.dynamicWindowTitle`): `◇` ready, `✦` working, `✋` action required [3p] | `~/.gemini/tmp/<project_hash>/chats/session-*.json` (one JSON per session) | `--resume <UUID>` (also `latest`, an index) | `--worktree` (experimental, opt-in setting) | native (npm) | yes: `GEMINI_API_KEY`, `GOOGLE_GENAI_USE_VERTEXAI`; a saved auth type wins (§3.6). Replaced by Antigravity CLI for free and Google One users on 2026-06-18 |
| **Qwen Code** | title with status by default (`ui.showStatusInTitle`); BEL on done and approval by default | `~/.qwen/projects/<sanitized-cwd>/chats/*.jsonl` | `--resume <id>`, `--fork-session` | `--worktree[=name]` | native | yes: `OPENAI_API_KEY`, `OPENAI_BASE_URL`, `OPENAI_MODEL` |
| **GitHub Copilot CLI** | `beep` on by default; title not documented | `~/.copilot/session-state/<id>/events.jsonl` (+ SQLite index); synced to GitHub by default | `--resume <id>` | `/new worktree` (in session) | native (winget, npm) | BYOK: `COPILOT_PROVIDER_BASE_URL`, `_TYPE`, `_API_KEY`, `COPILOT_MODEL` |
| **Cursor CLI** (`agent`) | screen text and a braille spinner only [orca] | `~/.cursor/projects/<cwd>/agent-transcripts/<id>/<id>.jsonl`; chats in SQLite | `--resume <chatId>` | `-w/--worktree [name]` | native (recent) | no: Cursor's service only |
| **OpenCode** (v1 `opencode-ai`; v2 `@opencode/cli`) | title set by default (text not verified); an HTTP server with events | SQLite `~/.local/share/opencode/opencode.db` | `-s/--session <id>` (v1) | no flag; v2 agent tools | v1: WSL recommended; v2: native binaries | yes: `OPENROUTER_API_KEY`, `AWS_*`, `GOOGLE_VERTEX_*`, `OPENCODE_CONFIG_CONTENT` |
| **Goose** | `GOOSE_CLI_BELL` (opt-in); ACP server | SQLite `sessions.db` under `%APPDATA%\Block\goose\` | `session --resume --session-id <id>`, `--fork` | none | native | yes: `GOOSE_PROVIDER`, `GOOSE_MODEL`, `GOOSE_PROVIDER__*` |
| **Aider** | `--notifications` (opt-in) | `.aider.chat.history.md` in the repo; no session ids | `--restore-chat-history` (the repo's one history) | none | native (Python) | yes, widest: litellm (`OPENROUTER_API_KEY`, `OLLAMA_API_BASE`, `AWS_*`, …) |
| **Amp** | none in the terminal (a plugin API) | server-side threads | `amp threads continue <id>` | none | unclear (WSL in the CLI doc) | no: Amp's service only |

---

## 2. The agent CLIs

### 2.1 OpenAI Codex CLI (`codex`, openai/codex)

- **Status signalling:**
  - **Terminal title:** `tui.terminal_title`, an ordered item list, defaults to `["spinner", "project"]`; `null` turns it off. [doc] https://learn.chatgpt.com/docs/config-file/config-reference.md. So by default a working Codex puts a spinner in its title, as Claude Code does. The glyphs and the idle form are to be recorded.
  - **OSC 7501 (Program Status Protocol):** Codex sends it since 0.163. [orca] https://github.com/stablyai/orca/blob/main/src/main/agent-hooks/README.md; spec https://www.superlogical.com/rex/docs/build/program-status. Kaava does not answer the `OSC 7501 ; ?` probe, as WT and xterm.js don't, so whether Codex sends records unasked is a recording question.
  - **Notifications:** `tui.notifications` (bool or a list of events), `tui.notification_method` = `auto | osc9 | bel` (auto prefers OSC 9), `tui.notification_condition` = `unfocused | always`. [doc] https://learn.chatgpt.com/docs/config-file/config-advanced.md. They come only if the user turned them on.
  - **`notify`:** an argv run with one JSON argument on `agent-turn-complete` (`thread-id`, `turn-id`, `cwd`, `input-messages`, `last-assistant-message`). User config only. [doc] same page.
  - **Hooks:** `PreModelRequest`, `PostModelRequest`, `PreToolUse`, `PermissionRequest`, `PostToolUse`, `Pre/PostCompact`, `SessionStart/End`, `SubagentStart/Stop`, `UserPromptSubmit`, `Stop`, `Interrupt`, in `~/.codex/config.toml` or a trusted repo's `.codex/`. [doc] config-reference. Orca installs them; Kaava doesn't.
  - **Server:** `codex app-server --listen stdio:// | ws://IP:PORT` (experimental); an OTEL exporter. [doc] https://learn.chatgpt.com/docs/cli/reference
- **Transcripts:** `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<timestamp>-<uuid>.jsonl`, JSONL. [doc] https://developers.openai.com/codex/cli/features; the date folders [3p] https://github.com/xiangz19/codex-ratelimit
  - Record types: `session_meta`, `turn_context`, `response_item`, `event_msg`, `compacted`. [3p] https://lin-guanguo.github.io/llm-memory-research/agent-cli/codex-session-file-schema/
  - **The session id** is a UUID made at start, in `session_meta.payload.id`. The user can't set it. [3p] https://github.com/openai/codex/discussions/3827
  - **Per project** only by the `cwd` inside each file, not by folder.
  - Prompt history: `$CODEX_HOME/history.jsonl`.
  - **No pid file.** A tab is linked by a new rollout's `cwd` and start time (the plan's §2.3).
- **Resume:** `codex resume [ID]`; `--last` (latest in this folder), `--all`. Non-interactive: `codex exec resume <ID | --last> "prompt"`. **Fork:** `codex fork`, `codex exec fork <ID> [PROMPT]`. [doc] cli/reference. Kaava would build only `resume <id>` (never `--last`), and `fork` only after a recording shows its interactive form takes an id.
- **Worktrees:** `--worktree` starts in a new managed git worktree, for interactive sessions, `fork`, `exec` and `exec fork`. It can't be combined with `exec resume`, `review`, `--ephemeral` or `--ignore-user-config`. [doc] cli/reference. Whether it takes a name, and where the worktree lives, are recording questions.
- **Providers:**
  - Config: `model_provider` and `[model_providers.<id>]` with `base_url`, `env_key`, `wire_api` (`responses` only), `http_headers`, `env_http_headers`, `auth.*`. Built-ins `openai`, `ollama`, `lmstudio` can't be overridden; `amazon-bedrock` (Mantle), `amazon-bedrock-runtime` and `gcp` are reserved ids. [doc] config-reference; [src] `codex-rs/model-provider-info/src/lib.rs`
  - **Env only, the honest limits:**
    - `CODEX_HOME` (default `~/.codex`, must exist) moves config, `auth.json`, logs and sessions. [doc] https://learn.chatgpt.com/docs/config-file/environment-variables
    - `OPENAI_BASE_URL` **does not redirect inference** in current source. Only the config key `openai_base_url` does (or `-c openai_base_url=…`). [src, via code search; the docs name only the key]
    - `OPENAI_API_KEY` only pre-fills the login prompt; `CODEX_API_KEY` is for non-interactive runs. [src]
    - `CODEX_OSS_BASE_URL` and `CODEX_OSS_PORT` move the built-in local providers (default `http://localhost:11434/v1`), but only with `--oss`. [src]
    - So **a provider other than the user's sign-in needs a config file or flags**: a `CODEX_HOME` the user prepared with its own `config.toml`, or `-c model_provider=… -c model_providers.x.base_url=…` (TOML-parsed dotted keys; the exact no-file case is [unverified]), or `--profile <name>` (overlays `<home>/<name>.config.toml`; `[profiles.*]` tables were removed in 0.134.0).
  - A trusted project's `.codex/config.toml` can't set `openai_base_url`, `model_provider` or `model_providers`. [doc] config-advanced
  - **`$CODEX_HOME/.env` is loaded and overwrites existing variables** (except names starting `CODEX_`). A stray `OPENAI_API_KEY` there beats the tab's. No project `.env` is read. [src] `codex-rs/arg0/src/lib.rs`
- **Windows:** native. `npm i -g @openai/codex`, a PowerShell installer, or `winget install OpenAI.Codex` (reported to lag npm). A native Windows sandbox. Native and WSL installs keep separate homes. [doc] https://developers.openai.com/codex/app/windows.md; [3p] https://blakecrosley.com/blog/install-update-codex-cli
- **Usage and limits, read-only:** `event_msg` records with `payload.type = "token_count"` hold `info.total_token_usage` (cumulative), `info.last_token_usage` and `info.model_context_window`. They also hold **`rate_limits.primary` and `.secondary`, each with `used_percent`, `window_minutes` (300 = 5 h, 10080 = 7 days) and `resets_at`**, plus `credits` and `plan_type`. Field names vary by version (`resets_in_seconds` in older builds). [3p] the schema page above

### 2.2 Gemini CLI (`gemini`, google-gemini/gemini-cli)

- **Its future:** on 2026-06-18 Google moved free, Google AI Pro/Ultra and Google One users to **Antigravity CLI** (`agy`). Gemini CLI still works with paid Gemini API keys and enterprise / agent-platform keys. [doc] https://developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/; https://9to5google.com/2026-06-17/gemini-cli-code-assist-shutting-down/. Orca already lists Antigravity [orca].
- **Status signalling:**
  - **Title:** `ui.dynamicWindowTitle` (default true) puts status in the title. `ui.showStatusInTitle` (default false) adds thoughts; `ui.hideWindowTitle` hides it; `CLI_TITLE` sets the text. [doc] https://geminicli.com/docs/reference/configuration/
  - The glyphs, from a third-party detector: `◇` ready, `✦` working, `⏲` silent working, `✋` action required ("✦ Gemini"). [3p] https://docs.rs/crate/tmai-core/0.8.2/source/src/detectors/gemini.rs. **The best default status signal of any CLI here, if confirmed**: it names "action required" in the title, which Claude's doesn't.
  - Notifications: `general.enableNotifications` (default false), `general.notificationMethod` = `auto | osc9 | osc777 | bell`. [doc] same page
  - Hooks: `BeforeTool`, `AfterTool`, `BeforeAgent`, `AfterAgent`, `Notification`, `SessionStart`, `SessionEnd`, `PreCompress`, `BeforeModel`, `AfterModel`, `BeforeToolSelection`. [doc] same page
- **Transcripts:** `~/.gemini/tmp/<project_hash>/chats/session-<date>-<id>.json`, **one JSON document per session** (rewritten, not appended), with `sessionId`, `projectHash`, `startTime`, `lastUpdated`, `messages`. [doc] https://geminicli.com/docs/cli/session-management/; [3p] https://lin-guanguo.github.io/llm-memory-research/agent-cli/gemini-session-files/. The project hash is SHA-256 of the absolute path; newer builds may use a slug from `~/.gemini/projects.json` [unverified]. Kept 30 days (`general.sessionRetention`).
- **Resume:** `-r/--resume [latest | <index> | <UUID>]`, `--list-sessions`, `--delete-session`; `/resume` (alias `/chat`) with `save | list | resume <tag>`. [doc] https://geminicli.com/docs/cli/cli-reference.md
- **Worktrees:** `-w/--worktree [name]` makes `.gemini/worktrees/<name>` on a same-named branch, only with `experimental.worktrees: true`. [doc] https://geminicli.com/docs/cli/git-worktrees/
- **Providers:** `GEMINI_API_KEY`; `GOOGLE_API_KEY` (Vertex express); `GOOGLE_GENAI_USE_VERTEXAI=true` with `GOOGLE_CLOUD_PROJECT`, `GOOGLE_CLOUD_LOCATION`; `GEMINI_MODEL`; `GOOGLE_GEMINI_BASE_URL` (HTTPS unless localhost); `GEMINI_CLI_HOME` moves the home. [doc] configuration and https://geminicli.com/docs/get-started/authentication/. No OpenRouter, Ollama, LM Studio, Bedrock or Azure, except through a Gemini-API-compatible proxy at `GOOGLE_GEMINI_BASE_URL` [unverified].
- **Windows:** native, `npm i -g @google/gemini-cli`; a `gemini.cmd` shim runs Node (so Kaava would start `node.exe` with the script, never `cmd.exe` under ConPTY). System settings in `C:\ProgramData\gemini-cli\settings.json`. [doc]
- **Usage:** `/stats [session | model | tools]` on screen; session files carry token counts. [doc] https://geminicli.com/docs/reference/commands/

### 2.3 Qwen Code (`qwen`, QwenLM/qwen-code)

A Gemini CLI fork that has moved toward Claude Code's conventions.
- **Status:** `ui.showStatusInTitle` (default **true**) puts the session name and status in the title; `general.terminalBell` (default true) rings on completion and on approval. [doc] https://qwenlm.github.io/qwen-code-docs/en/users/configuration/settings/
  - 23 hook events (Claude-like: `PreToolUse`, `PermissionRequest`, `Stop`, `SubagentStart`, `Notification` with `permission_prompt` / `idle_prompt`, …). [doc] https://qwenlm.github.io/qwen-code-docs/en/users/features/hooks/
  - `qwen serve` daemon with a bearer token. [doc] https://github.com/QwenLM/qwen-code
- **Transcripts:** `~/.qwen/projects/<sanitized-cwd>/chats/`, JSONL. [doc] https://qwenlm.github.io/qwen-code-docs/en/users/features/headless. How the id is derived is [unverified]. `general.chatRecording=false` turns recording (and resume) off.
- **Resume:** `--continue`, `--resume [id]`, `--fork-session`, `--list-sessions`. [doc] headless page
- **Worktrees:** `--worktree[=name | #PR | PR-URL]` → `<repo>/.qwen/worktrees/<slug>` on `worktree-<slug>`; an `enter_worktree` tool; `isolation: "worktree"` for subagents; `--resume <id> --worktree=x`. [doc] https://qwenlm.github.io/qwen-code-docs/en/users/features/worktree/
- **Providers:** env `OPENAI_API_KEY`, `OPENAI_BASE_URL`, `OPENAI_MODEL` (OpenRouter, Ollama `:11434/v1`, LM Studio `:1234/v1` documented); `modelProviders` in settings with `openai`, `anthropic`, `gemini`, `vertex-ai`; `QWEN_HOME`, `QWEN_RUNTIME_DIR`. [doc] https://qwenlm.github.io/qwen-code-docs/en/users/configuration/model-providers/
- **Windows:** native (PowerShell installer, or npm with Node 22+). [doc]

### 2.4 GitHub Copilot CLI (`copilot`)

- **Status:** `beep` setting (default true). A terminal title is not documented. Hooks (`sessionStart`, `userPromptSubmitted`, `preToolUse`, `permissionRequest`, `postToolUse`, `agentStop`, `notification` with `agent_idle`, `permission_prompt`, …) in `~/.copilot/hooks/` or `.github/hooks/`; it also reads `.claude/settings.json`. `--acp` starts an ACP server. [doc] https://docs.github.com/en/copilot/reference/hooks-reference; https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference
- **Transcripts:** `~/.copilot/session-state/<sessionId>/events.jsonl`, keyed by session; `session-store.db` (SQLite); `COPILOT_HOME` moves it. **Sessions sync to GitHub by default** ("chronicle"). [doc] https://docs.github.com/en/enterprise-cloud@latest/copilot/reference/copilot-cli-reference/cli-config-dir-reference; https://docs.github.com/en/copilot/how-tos/copilot-cli/chronicle
- **Resume:** `--resume [SESSION-ID]`, `--continue`, `/resume`. [doc] command reference
- **Worktrees:** `/new worktree` inside a session. [doc] command reference
- **Providers:** GitHub's models by default. BYOK by env: `COPILOT_PROVIDER_BASE_URL` (turns BYOK on), `COPILOT_PROVIDER_TYPE` = `openai | azure | anthropic`, `COPILOT_PROVIDER_API_KEY`, `COPILOT_MODEL`; no GitHub sign-in needed then; Ollama and LM Studio through their OpenAI-compatible URLs. [doc] https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/use-byok-models; https://github.blog/changelog/2026-04-07-copilot-cli-now-supports-byok-and-local-models/
- **Windows:** native; `winget install GitHub.Copilot` or npm `@github/copilot`; needs PowerShell 6+. [doc] https://docs.github.com/en/copilot/how-tos/copilot-cli/install-copilot-cli
- **Usage:** `/context`, `/limits`, `footer.showQuota`. [doc]

### 2.5 Cursor CLI (`agent`, formerly `cursor-agent`)

- **Status:** hooks in `~/.cursor/hooks.json` (the CLI has fired fewer than the IDE in some builds) [doc] https://cursor.com/docs/hooks; [3p] Cursor forum. No title status: Orca reads the approval menu and a braille spinner from the screen. [orca] https://github.com/stablyai/orca/blob/main/src/main/runtime/agent-state-rules/cursor.json
- **Transcripts:** `~/.cursor/projects/<encoded-cwd>/agent-transcripts/<id>/<id>.jsonl` (per project); CLI chats in `~/.cursor/chats/<hash>/<chatId>/store.db` (SQLite). [orca] https://github.com/stablyai/orca/blob/main/src/main/ai-vault/discovery/session-scanner-agent-sources.ts
- **Resume:** `--resume [chatId]`, `--continue`, `agent ls`. [doc] https://cursor.com/docs/cli/reference/parameters
- **Worktrees:** `-w/--worktree [name]` → `~/.cursor/worktrees/<repo>/<name>`; `--worktree-base <ref>`. [doc] same page
- **Providers:** Cursor's service only (`CURSOR_API_KEY`, `--model`). [doc]
- **Windows:** native now (`irm 'https://cursor.com/install?win32=true' | iex`). Its `agent.cmd` launcher forces Windows PowerShell 5.1 and has mangled quoted arguments. [doc] https://cursor.com/docs/cli/installation; [3p] forum

### 2.6 OpenCode (v1 `opencode-ai`, v2 `@opencode/cli`)

- **Two lines:** v2 shipped in Sep/Oct 2026 as a separate package with a shared background service and a new config schema; v1 is still npm's `latest`. [3p] https://capitalandcompute.net/md/opencode-2-0-what-changed.md
- **Status:** v1 sets the title (`OPENCODE_DISABLE_TERMINAL_TITLE` turns it off; text [unverified]); an HTTP server (`opencode serve`). v2: `GET /api/event` with `session.status`, `session.idle`, `permission.asked`; session routes with `interrupt` and `prompt`. [doc] https://opencode.ai/v1/docs/cli.md; https://opencode.ai/docs/server/. A server API is a status source Kaava would have to connect to: a design question for its own adapter plan.
- **Transcripts:** SQLite `~/.local/share/opencode/opencode.db` (`OPENCODE_DB`); `opencode debug paths`. Windows path [unverified]. [doc] https://opencode.ai/docs/troubleshooting/
- **Resume (v1):** `-c/--continue`, `-s/--session <id>`, `--fork`. v2's [unverified].
- **Worktrees:** no flag; v2 agent tools `worktree_create` etc. [doc] https://opencode.ai/docs/config/
- **Providers (v2 docs):** `OPENROUTER_API_KEY` (model `openrouter/<id>`); Ollama probed at `127.0.0.1:11434`; LM Studio `127.0.0.1:1234/v1`; Bedrock by the AWS chain (`AWS_PROFILE`, `AWS_ACCESS_KEY_ID`, `AWS_REGION`, `AWS_BEARER_TOKEN_BEDROCK`; a region alone doesn't turn it on); Vertex by ADC with `GOOGLE_VERTEX_PROJECT` / `GOOGLE_CLOUD_PROJECT`, `GOOGLE_VERTEX_LOCATION`; Azure `AZURE_RESOURCE_NAME`. `OPENCODE_CONFIG_CONTENT` takes inline JSON: env-only configuration. [doc] https://opencode.ai/docs/providers/; https://docs.opencode.ai/docs/config
- **Windows:** v1 recommends WSL; v2 ships native binaries. [doc] https://opencode.ai/v1/docs/index.md
- **`.env`:** runs on Bun, which loads a `.env` from the working folder by default [unverified for OpenCode].

### 2.7 Goose (`goose`; now aaif-goose/goose, formerly block/goose)

- **Status:** `GOOSE_CLI_BELL` (opt-in); `goose acp` and `goose serve` (ACP). [doc] https://goose-docs.ai/docs/guides/environment-variables; https://goose-docs.ai/docs/guides/goose-cli-commands
- **Sessions:** SQLite `sessions.db` since 1.10.0, under `%APPDATA%\Block\goose\` (`GOOSE_PATH_ROOT`); ids like `20251108_1`. [doc]
- **Resume:** `goose session --resume [--session-id ID | -n NAME]`, `--fork`; export to Markdown or JSON. [doc]
- **Worktrees:** none.
- **Providers:** `GOOSE_PROVIDER`, `GOOSE_MODEL` (env beats flags), `GOOSE_PROVIDER__TYPE / __HOST / __API_KEY`; Anthropic, OpenAI, OpenRouter, Ollama, Bedrock, Vertex, Azure, LM Studio. [doc] env-vars page; https://goose-docs.ai/docs/guides/cli-providers
- **Windows:** native CLI (`download_cli.ps1`). [doc] https://goose-docs.ai/docs/getting-started/installation

### 2.8 Aider (`aider`)

- **Status:** `--notifications` / `AIDER_NOTIFICATIONS` (opt-in), `--notifications-command`. No hooks, no title. [doc] https://aider.chat/docs/config/options.html
- **History:** `.aider.chat.history.md` and `.aider.input.history` **in the repository's root** (configurable). No session ids. [doc]
- **Resume:** `--restore-chat-history`: the repository's one history. [doc]
- **Worktrees:** none.
- **Providers:** litellm, by env: `AIDER_MODEL`, `OPENROUTER_API_KEY`, `OLLAMA_API_BASE`, `LM_STUDIO_API_BASE`, AWS credentials, `VERTEXAI_PROJECT`, `AZURE_API_*`; model prefixes `openrouter/`, `ollama_chat/`, `lm_studio/`, `bedrock/`, `vertex_ai/`. Also loads `.env` and `.aider.conf.yml` from the repo root. [doc] https://aider.chat/docs/llms.html
- **Windows:** native Python. [doc]

### 2.9 Amp (`amp`)

- **Status:** a TypeScript plugin API (`session.start`, `agent.start`, `agent.end`, `tool.call`, `tool.result`); sound or BEL notifications. [doc] https://ampcode.com/docs/plugin-api; https://ampcode.com/docs/cli/settings
- **Threads:** server-side (`T-…`); no local transcript found. `amp threads continue T-<id>`. [doc] https://ampcode.com/docs/threads
- **Providers:** Amp's service only (`AMP_API_KEY`). [doc] https://ampcode.com/manual
- **Windows:** the CLI page says WSL; the settings page gives a Windows path. Unclear.

### 2.10 Others, briefly

- **Factory Droid:** BYOK through `customModels` in `~/.factory/settings.json`; Claude-style hooks; sessions in `~/.factory/sessions` (`.jsonl`). [doc] https://docs.factory.ai/cli/byok/overview.md; [orca]
- **Kiro CLI:** hooks (`agentSpawn`, `userPromptSubmit`, `preToolUse`, `postToolUse`, `stop`; renamed in v3); sessions in `~/.kiro/sessions/cli/*.json`; sends OSC 7501. [doc] https://kiro.dev/docs/cli/hooks/; [orca]
- **Charm Crush:** many providers, native Windows; config moving from `crush.json` to `crushrc`. [doc] https://github.com/charmbracelet/crush
- **Antigravity CLI** (`agy`): Gemini CLI's successor for most Google users (§2.2). Not researched further here.
- **Cline CLI, Kilo CLI** (an OpenCode fork): sessions in `~/.cline/data/sessions`. [orca]

---

## 3. Providers, by environment, per CLI

### 3.1 Anthropic (Claude Code)

- **Credential precedence**, highest first: a cloud provider (`CLAUDE_CODE_USE_BEDROCK`, `_VERTEX`, `_FOUNDRY`); `ANTHROPIC_AUTH_TOKEN` (`Authorization: Bearer`); `ANTHROPIC_API_KEY` (`x-api-key`); `apiKeyHelper` (a setting); `CLAUDE_CODE_OAUTH_TOKEN`; `ANTHROPIC_PROFILE`; the subscription `/login`. [doc] https://code.claude.com/docs/en/authentication
- **An API key moves Claude off the subscription.** With `ANTHROPIC_API_KEY` set, interactive Claude asks once to approve it; the answer is remembered, and a declined key is then ignored silently (re-enabled in `/config`). [doc] https://code.claude.com/docs/en/env-vars; https://code.claude.com/docs/en/llm-gateway-connect
- **`ANTHROPIC_BASE_URL` alone keeps the subscription login,** and sends it to that host. A third-party host must be paired with `ANTHROPIC_AUTH_TOKEN`, or the user's subscription credential goes to it. [doc] https://code.claude.com/docs/en/llm-gateway ("Subscriptions and gateways"). **Kaava's templates always pair them.**
- **A settings `env` block beats the tab's environment.** An `env.ANTHROPIC_BASE_URL` in the user's `~/.claude/settings.json` (or a project's `.claude/settings.json`, after its trust prompt) silently wins over a profile's value. Without editing the user's files, the ways around it are a profile that sets `CLAUDE_CONFIG_DIR` to a folder the user prepared (settings, sign-in and history all move with it), or the flags `--settings '<json>'` and `--setting-sources`. [doc] https://code.claude.com/docs/en/env-vars ("Precedence"); https://code.claude.com/docs/en/cli-reference. Kaava can **read** the user's settings to warn ("your Claude settings set ANTHROPIC_BASE_URL, which wins over this profile"), never write them.
- **Models:** `ANTHROPIC_MODEL` (`--model` beats it), `ANTHROPIC_DEFAULT_OPUS_MODEL`, `_SONNET_`, `_HAIKU_` (Haiku also runs background tasks); `ANTHROPIC_SMALL_FAST_MODEL` is deprecated. OpenRouter also lists `ANTHROPIC_DEFAULT_FABLE_MODEL` and `CLAUDE_CODE_SUBAGENT_MODEL`. [doc] env-vars
- **Other:** `ANTHROPIC_CUSTOM_HEADERS` (newline-separated, 2.1.227+); `CLAUDE_CONFIG_DIR` (settings, history, plugins, `.credentials.json`; not settable from project settings); `DISABLE_TELEMETRY`, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` (any non-empty value, even `0`, turns them on); `CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS=1` for strict gateways; Remote Control is off when `ANTHROPIC_BASE_URL` is not Anthropic's. [doc] env-vars
- **`.env`:** no documented loading; a Bun-compiled binary, whether Bun's dotenv autoload is off is [unverified].
- **The terminal:** answering Claude's `OSC 7501 ; ?` probe makes it stop putting its spinner in the title. [orca] Kaava, like WT, must keep not answering it, or its recorded rule breaks.

### 3.2 AWS Bedrock

- **Claude Code:** `CLAUDE_CODE_USE_BEDROCK=1`; region `AWS_REGION` > `AWS_DEFAULT_REGION` > the profile's > `us-east-1`; credentials by the AWS chain (`AWS_PROFILE`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`) or `AWS_BEARER_TOKEN_BEDROCK` (skips the chain); optional `ANTHROPIC_BEDROCK_BASE_URL`, `CLAUDE_CODE_SKIP_BEDROCK_AUTH=1`; pin models with inference-profile ids (`us.anthropic.claude-opus-4-8`). The startup model check can offer to write a newer pin into the user's settings (Claude's own write, with the user's answer). [doc] https://code.claude.com/docs/en/amazon-bedrock
- **Claude Platform on AWS** (separate): `CLAUDE_CODE_USE_ANTHROPIC_AWS`, `ANTHROPIC_AWS_BASE_URL`, `ANTHROPIC_AWS_WORKSPACE_ID`. [doc] llm-gateway-connect
- **Codex:** `amazon-bedrock` (Mantle) and `amazon-bedrock-runtime` providers by the AWS chain; selected by config or `-c model_provider=amazon-bedrock`. Region from env [unverified]. [doc] config-reference
- **OpenCode:** the AWS chain; `AWS_REGION`; `AWS_BEARER_TOKEN_BEDROCK`. [doc] providers
- **Goose, Aider:** `GOOSE_PROVIDER=aws_bedrock` [unverified id]; Aider `bedrock/<model>` with AWS env.

### 3.3 Google Vertex AI

- **Claude Code:** `CLAUDE_CODE_USE_VERTEX=1`, `ANTHROPIC_VERTEX_PROJECT_ID` (beats `GOOGLE_CLOUD_PROJECT`), `CLOUD_ML_REGION` (`global`, `us`, `eu` or a region; default `us-east5`), `VERTEX_REGION_CLAUDE_*` per model; ADC or `GOOGLE_APPLICATION_CREDENTIALS`; optional `ANTHROPIC_VERTEX_BASE_URL`, `CLAUDE_CODE_SKIP_VERTEX_AUTH`. A separate Anthropic-managed offering: `CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD`. [doc] https://code.claude.com/docs/en/google-vertex-ai
- **Gemini CLI:** `GOOGLE_GENAI_USE_VERTEXAI=true`, `GOOGLE_CLOUD_PROJECT`, `GOOGLE_CLOUD_LOCATION`, ADC or `GOOGLE_APPLICATION_CREDENTIALS` (absolute); unset `GEMINI_API_KEY` and `GOOGLE_API_KEY`, or use `GOOGLE_API_KEY` for express mode. [doc] https://geminicli.com/docs/get-started/authentication/
- **OpenCode:** `GOOGLE_VERTEX_PROJECT` (or `GOOGLE_CLOUD_PROJECT`, `GCP_PROJECT`), `GOOGLE_VERTEX_LOCATION` (default `us-central1`). [doc] providers
- **Codex:** a reserved `gcp` provider id; config only.

### 3.4 Microsoft Foundry (Claude Code)

`CLAUDE_CODE_USE_FOUNDRY=1`; `ANTHROPIC_FOUNDRY_RESOURCE` (a name, never a URL) or `ANTHROPIC_FOUNDRY_BASE_URL`; `ANTHROPIC_FOUNDRY_API_KEY`, or `ANTHROPIC_FOUNDRY_AUTH_TOKEN` (wins), or Entra's default chain; model variables must be deployment names. [doc] https://code.claude.com/docs/en/microsoft-foundry

### 3.5 OpenRouter

- **Claude Code:** `ANTHROPIC_BASE_URL=https://openrouter.ai/api` (no `/v1`: `/api/v1` gives 404), `ANTHROPIC_AUTH_TOKEN=<key>`, `ANTHROPIC_API_KEY=""` (explicitly empty, per OpenRouter). Anthropic's precedence says the bearer token wins anyway, but an "auth conflict" warning shows; OpenRouter also advises `/logout` once. Only Anthropic upstreams are guaranteed. [doc] https://openrouter.ai/docs/guides/guides/claude-code-integration. Whether an empty variable in a Windows environment block reaches Claude as empty or as absent is a recording check; Kaava's template unsets it.
- **Codex:** a custom provider, `base_url = "https://openrouter.ai/api/v1"`, `env_key = "OPENROUTER_API_KEY"` (OpenRouter recommends a command `auth` block for the model list). Config or `-c` only. [doc] https://openrouter.ai/docs/cookbook/coding-agents/codex-cli.md
- **Qwen Code:** `OPENAI_BASE_URL=https://openrouter.ai/api/v1`, `OPENAI_API_KEY`. **OpenCode, Aider:** `OPENROUTER_API_KEY` and an `openrouter/` model. **Copilot CLI:** `COPILOT_PROVIDER_BASE_URL=https://openrouter.ai/api/v1`, `COPILOT_PROVIDER_API_KEY` [unverified for OpenRouter specifically].

### 3.6 Ollama and LM Studio (local)

- **Ollama, Anthropic-compatible:** `http://localhost:11434`, any placeholder key; `/v1/messages` only (no `count_tokens`, no prompt caching, no `tool_choice`; approximate token counts). [doc] https://docs.ollama.com/api/anthropic-compatibility
  - Claude Code: `ANTHROPIC_BASE_URL=http://localhost:11434`, `ANTHROPIC_AUTH_TOKEN=ollama`, `ANTHROPIC_API_KEY=""`, and a model (`--model`, or `ANTHROPIC_MODEL`); a tool-capable model with 64k+ context. `ollama launch claude` does the same. [doc] https://docs.ollama.com/integrations/claude-code
- **Ollama, OpenAI-compatible:** `http://localhost:11434/v1/` (`/chat/completions`, stateless `/responses`). `OLLAMA_HOST` is the server's bind address (default `127.0.0.1:11434`). [doc] https://docs.ollama.com/api/openai-compatibility; https://docs.ollama.com/faq
  - Codex: `codex --oss`, or `ollama launch codex`. **`ollama launch codex --config` writes `~/.codex/ollama-launch.config.toml`**, Codex's own config: Kaava never runs it. `CODEX_OSS_BASE_URL`, `CODEX_OSS_PORT` apply with `--oss`. [doc] https://docs.ollama.com/integrations/codex; [src]
- **LM Studio:** OpenAI-compatible on `:1234/v1`; **Anthropic `/v1/messages` since 0.4.1 (2026-01-30)**. [doc] https://lmstudio.ai/changelog/lmstudio/lmstudio-v0.4.1
  - Claude Code: `ANTHROPIC_BASE_URL=http://localhost:1234`, `ANTHROPIC_AUTH_TOKEN=lmstudio` (or the real token with Require Authentication), `CLAUDE_CODE_ATTRIBUTION_HEADER=0`; bug reports exist on 0.4.19–0.4.20 with tool use. [doc] https://lmstudio.ai/docs/integrations/claude-code
  - Codex: `codex --oss --local-provider lmstudio -m <model>` over `/v1/responses`. [doc] https://lmstudio.ai/docs/integrations/codex

### 3.7 `.env` files and other places a key can come from

| CLI | What it loads | Can it override a profile? |
|---|---|---|
| Gemini CLI | the first of `.gemini/.env`, `.env` from the working folder upward, then `~/.gemini/.env`, `~/.env` [src `packages/cli/src/config/settings.ts`] | **no**: it never overrides a variable already set. But in an **untrusted** folder it still loads `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `GOOGLE_CLOUD_PROJECT`, `GOOGLE_CLOUD_LOCATION` from the repo when the profile leaves them unset, and in a trusted one a repo `.env` can set `GOOGLE_GEMINI_BASE_URL`. `--ignore-env` or `advanced.ignoreLocalEnv` turns it off. It strips variables named `*KEY*`/`*TOKEN*` from its tool subprocesses. |
| Gemini CLI (auth) | a saved `security.auth.selectedType` in settings | **yes**: `configuredAuthType || getAuthTypeFromEnv()` [src `validateNonInterActiveAuth.ts`]. A profile needs its own `GEMINI_CLI_HOME`. |
| Codex | `$CODEX_HOME/.env` only | **yes**: it overwrites existing variables (not `CODEX_*`) [src] |
| Claude Code | a settings `env` block (user, project, local) | **yes** (§3.1) |
| Aider | `.env` and `.aider.conf.yml` in the repo root | [unverified] precedence |
| OpenCode | Bun's `.env` autoload [unverified] | [unverified] |


### 3.8 DeepSeek (added 2026-11-27, lane AP-B: the user's Q13, a first-class preset)

Read on 2026-11-27 from DeepSeek's own pages (public, fetched with no sign-in).
- **Claude Code, through DeepSeek's Anthropic-compatible endpoint:** `ANTHROPIC_BASE_URL=https://api.deepseek.com/anthropic` (no `/v1`), `ANTHROPIC_AUTH_TOKEN=<DeepSeek API key>`, and the models `ANTHROPIC_MODEL`, `ANTHROPIC_DEFAULT_OPUS_MODEL`, `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL`, `CLAUDE_CODE_SUBAGENT_MODEL`. [doc] https://api-docs.deepseek.com/quick_start/agent_integrations/claude_code
  - Its example sets them all to `deepseek-flash[1m]`, Haiku and subagents to `deepseek-flash`, and adds `CLAUDE_CODE_EFFORT_LEVEL=max` and `CLAUDE_CODE_AUTO_COMPACT_WINDOW=786432`.
  - It maps `claude-opus*` names to `deepseek-v4-pro` ("billed at the V4 Pro price") and `claude-sonnet*` and `claude-haiku*` to `deepseek-flash`.
  - The model ids on its pages are `deepseek-v4-pro` and `deepseek-flash`. `deepseek-v4-flash` appears on none of them; OpenCode's page shows the display name "DeepSeek-V4-Flash".
  - The older address `api-docs.deepseek.com/guides/agent_integrations/claude_code` answers 404 now; `guides/anthropic_api` points to the page above.
  - Kaava's preset also removes `ANTHROPIC_API_KEY` (not on DeepSeek's page): by §3.1's precedence the bearer token wins anyway, but an Anthropic key left in the user's environment would otherwise travel with every DeepSeek tab.
- **Codex:** a `[model_providers.deepseek]` with `base_url = "https://api.deepseek.com/"` and `wire_api = "responses"`, `model = "deepseek-flash"`. Its example keeps the key in the file (`experimental_bearer_token`) and offers a setup script that edits `~/.codex`. Kaava's template does neither: it names the key's variable with Codex's `env_key = "DEEPSEEK_API_KEY"` (as §3.5's OpenRouter provider does), so the key comes from the profile and no file holds it. [doc] https://api-docs.deepseek.com/quick_start/agent_integrations/codex
- **OpenAI-compatible, any CLI:** base URL `https://api.deepseek.com` (DeepSeek's first-call page). Qwen Code: `OPENAI_BASE_URL`, `OPENAI_API_KEY`, `OPENAI_MODEL` (§2.3). [doc] https://api-docs.deepseek.com/
- **OpenCode:** a built-in `deepseek` provider, chosen with `/connect` (the key typed into OpenCode, which stores it itself). For an environment-only profile: `OPENCODE_CONFIG_CONTENT` (§2.6) naming the provider and the key's variable `DEEPSEEK_API_KEY` [unverified: the variable OpenCode reads unprompted]. [doc] https://api-docs.deepseek.com/quick_start/agent_integrations/opencode

---

## 4. Orca (stablyai/orca, MIT): what it does

- **About 40 preconfigured CLIs** (any CLI can be launched), each with the permission-bypass flag Orca passes. The list: Claude Code, Claude agent teams, Codex, Grok, Copilot CLI, OpenCode, Pi, OMP, Prime Agent, Antigravity, Ante, Aider, Goose, Amp, Kilocode, Kiro, Charm Crush, Auggie, Autohand, Cline, CodeBuddy, Codebuff, Freebuff, Command Code, Muse, DeepSeek Harness, ZCode, Continue, Cursor CLI, Devin, Droid, Kimi, Mistral Vibe, MiniMax, Qwen Code, Rovo Dev, Hermes, OpenClaw, Trae. https://github.com/stablyai/orca/blob/main/docs/site/content/docs/agents/supported.mdx
- **Status detection, three layers** (https://github.com/stablyai/orca/blob/main/src/main/agent-hooks/README.md):
  1. **Managed hooks and plugins written into each CLI's own config** (22 installers, e.g. `~/.copilot/hooks/orca.json`, an Amp plugin file), posting to a loopback server, with an endpoint file re-read per call and a WSL relay. https://github.com/stablyai/orca/blob/main/src/main/agent-hooks/installation/managed-agent-hook-registry.ts
  2. **OSC 7501**, parsed from the PTY; **Orca answers the probe**, which (for Claude) turns off the spinner title.
  3. **Title and screen-text rules** in a JSON rules engine, shipped as an updatable bundle. https://github.com/stablyai/orca/tree/main/src/main/runtime/agent-state-rules
- **ACP** drives Goose and Copilot for a native chat view.
- **Worktrees:** one per task, made by Orca, with shared folders linked and setup scripts run; deleting one removes the branch. https://github.com/stablyai/orca/blob/main/docs/site/content/docs/model/worktrees.mdx
- **Sessions:** a daemon owns the PTYs; the "AI Vault" scans each CLI's transcript store. https://github.com/stablyai/orca/blob/main/src/main/ai-vault/discovery/session-scanner-agent-sources.ts

**For Kaava:**
- Layers 1 and 2 are out: they write the user's config and change how the CLI draws, which breaks parity with Windows Terminal.
- Layer 3 is Kaava's approach, with recorded rules per CLI instead of a downloaded bundle.
- Orca's rule files and its list are a useful checklist for future recordings.
- Kaava making worktrees itself waits for the mutating git work.

---

## 5. The second adapter: Codex CLI or Gemini CLI

| Need | Codex CLI | Gemini CLI |
|---|---|---|
| A status signal by default, no config | title spinner (`["spinner","project"]`) | title glyphs incl. "action required" (stronger, if confirmed) |
| Transcript Kaava can tail cheaply | JSONL, appended | one JSON file rewritten per update: each change is a whole-file read |
| A link to a tab without a pid file | `session_meta` with `cwd` and start time | the project hash and `startTime` |
| Resume a chosen session | `codex resume <id>` | `--resume <UUID>` |
| Own worktrees | `--worktree` | `--worktree`, experimental, needs a setting |
| A home folder for scratch tests | `CODEX_HOME` | `GEMINI_CLI_HOME` |
| Honest limit numbers for the forecaster | **`rate_limits` with used percentages and resets in the rollout** | `/stats` on screen only |
| Provider by environment alone | weak: needs a prepared `CODEX_HOME` or `-c` | good: `GEMINI_API_KEY`, Vertex variables (but a saved auth type wins) |
| Its user base on this account type | ChatGPT plans and API keys | free and Google One users moved to Antigravity CLI on 2026-06-18 |
| Windows | native, native sandbox | native |

**Chosen: Codex CLI.** It fits Kaava's existing pieces most closely: an appended JSONL transcript the Spy's tailer reads as it reads Claude's, a resume by id, its own worktree flag, and the forecaster's first honest limit source outside Claude. Its weak point is choosing a provider by environment alone. That is handled by a profile pointing `CODEX_HOME` at a folder the user prepared, with the config text shown for Copy (the controller plan's MC9 pattern), not by Kaava writing it. Gemini CLI comes third, or Antigravity CLI in its place once researched. **Qwen Code** is a strong fourth (status in the title and BEL by default, JSONL, resume, worktrees, env-only providers).

## 6. Open questions for the recordings

1. Codex's title glyphs while working, idle and waiting on an approval; the cursor mode during an approval; bracketed paste; whether it sends OSC 7501 or OSC 9 unasked.
2. Codex `--worktree`: does it take a name, and where does the worktree live? `codex fork`'s interactive form with an id.
3. Codex on Windows: where the npm shim's native `codex.exe` lives; the rollout path under `%USERPROFILE%\.codex`.
4. An empty variable (`ANTHROPIC_API_KEY=`) in a Windows environment block: does Claude see it as empty or as unset?
5. Gemini's title text, and whether the session JSON is rewritten whole on each turn.
