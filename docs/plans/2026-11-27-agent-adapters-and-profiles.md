# Agent adapters, launch profiles and the key store: implementation plan

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task.

**Goal:** the roadmap's "Later: every major agent CLI and model provider". The user's words: "we should be able to work with all major providers and distributors of models easily." Claude comes first. Three pieces:
- **Agent adapters.** Status signals, session recovery and transcripts, the Spy, worktree creation and the Build Map's lead role sit behind one adapter interface. Claude Code is the first adapter, and it moves behind the seam with no change of behaviour. One second adapter proves the seam.
- **Launch profiles.** A profile is a named set of environment variables for a tab's start, like a Windows Terminal profile: Anthropic with an API key, Bedrock, Vertex, OpenRouter, Ollama, LM Studio. Chosen per tab, with a default per project. **Environment only:** Kaava never edits an agent's own config files.
- **A key store.** API keys sealed with DPAPI, passed only into the process environment of the tab whose profile names them. Never in a project, a log, a snapshot or a message to the UI.

The documents this builds on:
- `docs/research/2026-11-27-agent-clis-and-providers.md` (**AC**, written with this plan): each agent CLI's status signals, sessions, resume flags, worktrees, provider variables and Windows support, and each provider's variables per CLI.
- `docs/plans/2026-11-25-phase1-persistence-recovery.md` ("Phase 1"): **the hard parity rule**; D6 (the link through the pid file), D7 (Resume's folder), D8 (never a second writer), **D10 (never `--continue`)**, D11 (only ids, offsets and the sealed brief stored), D15 (a CLI typed inside a shell tab is not linked); gate **E14** and `tests/parity_claude.rs`.
- `docs/plans/2026-11-26-agent-spy-status-bar.md` ("the Spy plan"): the tailer, the model, the watch, A1–A10, and its rule "the Claude adapter stays an adapter … the protocol speaks of children, tools and checks, not Claude".
- `docs/research/2026-11-25-persistence-privacy.md` (**P**): §4.1, DPAPI and its threat model; `state/seal.rs` and `state/keys.rs` as built.
- `docs/research/2026-11-24-claude-terminal-signals.md`: the title and cursor rule, the model for recording any CLI's signals.
- `docs/design/DESIGN.md`: §1 (idle costs nothing; honest status), §2 ("the rail is Claude-only … role glyphs and identity colours, not provider logos, so other providers can slot in later"), §13 ("Providers other than Claude" out of scope until now).
- The deferral rows that point here: the Spy plan ("Spy for other agent CLIs"), the radar plan ("Other agent CLIs"), the review plan ("Reviews for other agent CLIs"), the controller plan ("Other agent CLIs as recipients"), the forecaster plan ("Other agent CLIs' usage").
- The user's notes: Kaava's priorities (Windows first, Claude first, multi-provider through adapters and launch profiles; speed and native parity are gates); the plugin-cost warning before any real-CLI test; agent-hour estimates.

**The hard rules** (the user's, not provisional; Phase 1's, widened to every agent):
- **The CLI starts exactly as typed.** Kaava starts an agent with the arguments the user's action names (none, for a new tab) and the user's own environment, plus **only** the variables of the launch profile the user chose for that tab. With the default profile ("Your environment") nothing is added: today's E14 holds unchanged.
- **Kaava never writes an agent's config, hooks, plugins, rules or `.env` files**, and never anything under an agent's home (`~/.claude`, `CODEX_HOME`, `~/.gemini`, …). Linking, the Spy, briefs and usage read only. *One narrow exception, the user's ("Decided 2026-11-27: per-project model and effort", at the end): one key in a project's `.claude/settings.local.json`, only after the user approves the exact diff; never global settings.*
- **Each adapter builds its resume and isolation flags in one module**, on a click only, and never a "continue the last one" form (`--continue`, `resume --last`, `--resume latest`): D10 widened.
- **Honest only.** A CLI whose signals Kaava hasn't recorded shows the neutral states (DESIGN §7's rule in `state/agents.ts`: idle, then Done or Failed from its exit). Nothing is inferred.

**Orca, compared** (AC §4): Orca (stablyai/orca, MIT) supports about 40 CLIs. Its status comes in three layers:
1. **hooks and plugins it writes into each CLI's own config**;
2. **OSC 7501**, whose probe Orca answers (which turns off Claude Code's spinner title);
3. title and screen-text rules.

Kaava keeps the opposite rule: no hooks, no config, and no answer to the OSC 7501 probe, as Windows Terminal gives none. What Kaava gives up is exact status for CLIs that say nothing in their terminal. What it keeps is native parity (the CLI draws and behaves as it does in Windows Terminal) and a user config it never changes. Orca's rule files and its list are a checklist for future recordings; layers 1 and 2 are not adopted.

---

## 1. Decisions (provisional; each is a question at the end)

- **AP1. One adapter trait in the supervisor, one adapter object in the desktop, one shared fixture.** The supervisor's `agents::Adapter` (§2.2) owns everything agent-specific on the Rust side; the desktop's `AgentAdapter` (`apps/desktop/src/state/agents.ts`, which exists today) keeps the labels and the phase rule for the UI. Both read **one fixture of signal cases per adapter** (`crates/kaava-supervisor/tests/fixtures/agent-phases/<id>.json`), so the two phase rules can't drift (gate P7).
- **AP2. Claude moves behind the seam first, with no change of behaviour.** Part A is a refactor gated by every existing test passing with its assertions unchanged, E14 and A1–A10 included. No second adapter lands until Part A is merged.
- **AP3. The second adapter is OpenAI's Codex CLI** (AC §2.1, chosen in AC §5):
  - by default its title carries a spinner while it works (`tui.terminal_title = ["spinner", "project"]`), as Claude's does;
  - its sessions are appended JSONL files, with the session id and `cwd` in the first record, so the Spy's tailer reads them as it reads Claude's;
  - `codex resume <id>` resumes a chosen session, and `--worktree` is its own isolation flag;
  - `CODEX_HOME` moves its whole folder, so tests use scratch homes, as `KAAVA_CLAUDE_CONFIG_DIR` does;
  - its rollouts carry **rate-limit percentages with resets**, the forecaster's first honest source outside Claude;
  - it runs natively on Windows.

  Its weak point: **a provider can't be chosen by environment alone.** `OPENAI_BASE_URL` doesn't redirect inference in current source; only config does (AP5's answer). Gemini CLI is weaker on transcripts and the forecaster, and on 2026-06-18 its free and Google One users moved to Antigravity CLI. It is third, or Antigravity in its place (question 2).
- **AP4. Each adapter declares what it can do** (`Caps`, §2.2): link, Spy (lead only, or with children), file edits for the radar, resume by id, fork, isolated sessions, composer, usage source, lead role. Every surface asks the capability, never the program: the composer's `NotClaude` refusal becomes `NotAnAgent` / `CannotType`, the review's `Program::Claude` check becomes `caps.transcript`.
- **AP5. A launch profile is environment only.** A profile is `{ id, name, agent, set: [(NAME, value | secret)], unset: [NAME] }`. It has no arguments and no working folder, and Kaava writes no config file.
  - A profile may set a variable that a CLI reads its config location from (`CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `GEMINI_CLI_HOME`), pointing at a folder **the user** prepared. Kaava passes the name and never writes there (question 3).
  - **This is how Codex gets other providers** (AC §2.1): a profile sets `CODEX_HOME` to a folder that holds the user's own `config.toml` with the provider (OpenRouter, Bedrock, Ollama through `model_provider = "ollama"`) and the key's variable name (`env_key`). The key itself comes from the profile.
  - The template shows that `config.toml` text with **Copy**, as the controller plan's MC9 shows native config, and says where to put it. Kaava doesn't make the folder or write the file.
  - It is the same for Claude when the user's own settings `env` block would override the profile (§2.4).
- **AP6. Profiles layer as Windows does: the user's fresh environment, then the profile.** `set` replaces (case-insensitive names), `unset` removes. Shown before the first use as a diff: "adds ANTHROPIC_BASE_URL, ANTHROPIC_AUTH_TOKEN (secret), removes ANTHROPIC_API_KEY".
- **AP7. Chosen per tab, defaulted per project.** New tab uses the project's default profile, else "Your environment". The tab chip names a non-default profile ("Bedrock"). **Resume and Fork reuse the tab's profile by id**, since a Bedrock conversation resumed against the Anthropic API would fail or bill the wrong account. A deleted profile refuses Resume with "its profile is gone", offering a choice.
- **AP8. Templates, not magic.** Customize → Profiles offers templates, each filled with the documented variable names (AC §3) and a link to the doc. The user edits the values; nothing is probed or downloaded.
  - **For Claude Code:** Anthropic API key, Bedrock, Vertex, Microsoft Foundry, OpenRouter, Ollama, LM Studio.
  - **For Codex:** OpenRouter, Bedrock, Ollama, LM Studio, each as AP5's prepared `CODEX_HOME` with its `config.toml` text for Copy.
- **AP9. The key store seals each secret with DPAPI on its own,** reusing `state/seal.rs`'s `Wrap` trait and flags (CurrentUser, `CRYPTPROTECT_UI_FORBIDDEN`), with entropy `kaava-secret-v1:<id>`. Secrets never expire (unlike the day keys, which go after 8 days). A secret is unwrapped only at a spawn, into that spawn's environment block, and the buffer is zeroed after `CreateProcessW` returns.
- **AP10. The key store is write-only from the UI.** The UI sends a value once (`SecretSet`) and is told only `{ id, name, set_at, used_at }`. No message ever carries a value back. There is no export and no "show".
- **AP11. Live secret values are redacted from what Kaava stores.** Before a screen snapshot, a timeline frame, a brief or a log line is sealed or written, every value of a secret in use by any live tab is replaced with `••••` (exact match, also its UTF-16 form in logs). This covers a CLI or a shell printing its own environment. It does not cover the agent's own transcript (the agent's file, which Kaava never writes), and the docs say so.
- **AP12. Isolated sessions only where the CLI has its own worktree flag.**
  - Claude's `--worktree <name>` is built today.
  - Codex's `--worktree` is offered once the recording (C0) shows whether it takes a name and where its worktree lives. Gemini's (experimental, behind a setting), Qwen's and Cursor's come with their adapters.
  - For a CLI without such a flag, "New isolated session" is not offered. Kaava making worktrees itself needs the mutating git wrapper (RS N3, S3b) and stays deferred.
- **AP13. No provider network calls.** Kaava never calls a provider's API (balance, credits, model lists), never proxies, and never tests a key by using it. Usage for an API-key profile is tokens from the transcript times the pinned price table, labelled "est." (the forecaster's rule).
- **AP14. A non-Claude agent tab is a shell to an old client.** `SessionInfo.program` stays `claude | shell` on the wire; a new optional `agent: "codex"` field (and `profile`) is added. A protocol-v1 client (kaava-native M1) sees a Codex tab as a shell: neutral states, never a composer recipient. Nothing unknown is sent in an enum it parses (gate P11). *Update (robustness lane):* kaava-ipc's descriptive enums now read a value they don't know as `Unknown` instead of failing the message (`Program` among them: a third program type no longer drops a `sessions` list), and the supervisor refuses a `spawn` of one; refusals and what a client sends stay strict. The list and the reasons are in kaava-ipc's crate docs, "Forward compatibility". AP14 still holds: the wire is unchanged, and an older client keeps its own copy.

## 2. Design

### 2.1 Today's Claude-specific code, and where each piece goes

Everything below is Claude-only today. "Adapter" means the method of §2.2 it moves behind; "neutral" means it is already agent-neutral and stays where it is.

**Supervisor (`crates/kaava-supervisor/src/`):**

| Where | What it does for Claude | After |
|---|---|---|
| `agents/mod.rs` | "One agent today, so no adapter trait yet: `claude` is the adapter." | the trait, the registry `ADAPTERS`, `adapter(id)` |
| `agents/claude/mod.rs` `claude_dir` | Claude's folder: `KAAVA_CLAUDE_CONFIG_DIR`, `CLAUDE_CONFIG_DIR` from the tab's env, `%USERPROFILE%\.claude`; refused in a test | `Adapter::home(tab_env)`; the test guard (`allowed`) becomes `agents::guard_home`, shared |
| `programs.rs` `claude_program`, `resolve_claude` | `KAAVA_CLAUDE_PATH`, the npm `claude.cmd` shim resolved to the wrapped `claude.exe` (no `cmd.exe` under ConPTY) | `Adapter::resolve(env)`; `Program::Claude`'s arm in `spawn_spec` calls it; `resume_spec` takes the adapter |
| `agents/claude/pidfile.rs`, `link.rs`, `watch.rs` (`PidWatch`) | the link: `sessions/<pid>.json` matched by PID and process start, the pure matcher L1–L18, one change notification | `Adapter::linker()` returns a `Linker`; `PidWatch` is Claude's; `LinkHub` (`session.rs` ~1958) holds a `Box<dyn Linker>` per adapter in use |
| `agents/claude/folder.rs`, `locate.rs` | the project-folder name, a transcript found by id | `Adapter::transcript(home, conv, cwd)` |
| `agents/claude/tail.rs` | the offset tailer (neutral: read, close, split on `\n`, identity, first-read cap) and Claude's record parser (`events`, `NEEDLES`, `FileEdit`, `Prompt`, usage spans) | the tailer moves to `agents/tail.rs` (neutral); the parser becomes `Adapter::records()` returning a `RecordParser` |
| `agents/claude/spy.rs` | the Spy model over `tail::Event` and subagents' meta files | the model stays, over neutral `agents::record::Event`; meta files are Claude's `children` source |
| `agents/claude/spy_watch.rs` (`SpyHub`, `Reader`, `classify`) | which files to watch (`projects/<f>/`, `<id>/subagents/`), the filter, debounce and coalescing | the hub, debounce and coalescing go neutral (`agents/spy_watch.rs`); `Reader`'s file set and `classify` become `Adapter::watch_set()` |
| `agents/claude/transcript.rs`, `brief.rs` | a transcript's tail; the brief's items | `transcript.rs` neutral; `brief.rs` reads neutral events, so any adapter with `caps.transcript` gets a brief |
| `agents/claude/checks.rs` | build and test runs from `Bash`/`PowerShell` tool calls | over neutral `ToolUse { kind: Shell, command }` events: any adapter that reports shell calls feeds it |
| `agents/claude/receipts.rs` | the composer's receipts from `user` and `queue-operation` records | over neutral `Prompt` events |
| `agents/claude/resume.rs` | the checks and the **only** `--resume`/`--fork-session` builder | `Adapter::resume_args(mode, id) -> Option<Vec<String>>` and `Adapter::resume_check`; each adapter's own `resume.rs` is its only builder (P2's guard per adapter) |
| `agents/claude/worktree.rs` | `--worktree <name>`, the preflight N13, `.gitignore` consent | `Adapter::isolate_args(name) -> Option<Vec<String>>`; the preflight and the `.gitignore` consent are neutral (`repo/isolate_preflight.rs`) |
| `agents/claude/clock.rs` | Claude's RFC 3339 timestamps | neutral (`agents/clock.rs`) |
| `timeline/capture.rs` `phase` | **Claude's title/cursor rule, applied to every session** (used by `session.rs` 827, 1488, 1508, 3620: timeline triggers, the composer's phase, Interrupt, Isolate's idle check) | `Adapter::phase(facts)`; a session with no adapter gets `None` (no frame triggers, never a recipient) |
| `signals.rs` | settles and coalesces title, cursor, OSC 9;4, bell | neutral, unchanged |
| `compose.rs` `check`, `interrupt` | `program != Program::Claude` → `NotClaude` | `caps.composer`; the reason keeps its wire name for old clients |
| `radar/isolate.rs`, `radar/mod.rs` | Claude-only Isolate; edits from the Spy's `Touched` | Isolate asks `isolate_args`; the index takes neutral `FileEdit`s from any adapter |
| `review/mod.rs`, `review/sources.rs` | Claude-only review; failed children from Claude's `TaskNotification` | `caps.transcript`; children only with `caps.children` |
| `usage/*` (`reader.rs`, `record.rs`, `dedupe.rs`, `statusline.rs`, `service.rs`) | Claude transcripts' `message.usage`, the opt-in status-line samples | the service takes a `UsageSource` per adapter: Claude's as built; Codex's rate limits and tokens (§2.7) |
| `timeline/store.rs` (`timeline_agents`), `state/records.rs` (`"claude"`) | per-program settings; the program column | an `agent` column (a migration in `state/db.rs` `MIGRATIONS`); the setting reads "agents" for any adapter |
| `session.rs` 2379, 2831 (`"Claude Code"`), `spawn_linked`, `follow_link`, `brief`, `resume_*`, `isolate_*` | names and wiring | names from `Adapter::label`; wiring through the trait |

**Desktop (`apps/desktop/src/`):**

| Where | Today | After |
|---|---|---|
| `state/agents.ts` | `AgentAdapter { id, label, launch, detect, classify }`, `CLAUDE`, `AGENTS = [CLAUDE]` | `CODEX` added; `detect` reads the session's `agent` field; `launch` gains the profile menu; `classify` tested against the shared fixture |
| `protocol.ts` `Program` | `'claude' \| 'shell'` | unchanged; `SessionInfo.agent?`, `.profile?`; `spawnAgent(...)` |
| `ui/Rail.tsx`, `spy.ts`, `review.ts`, `compose.ts`, `ui/BuildMap.tsx` | Claude-only wording and gates in places | read `caps` from the session's adapter; "subagents" only where `caps.children` |
| `ui/Customize.tsx` | no profiles | **Profiles** (lazy chunk, §2.5) |

**The Build Map's lead role** (`build_plan.rs`, `plan_watch.rs`) is agent-neutral already: the plan file is the lead's, read-only. Only the Start chips' prompt words are Claude's ("use subagents"). `Caps::lead` gives each adapter its words (a CLI with no subagents is asked to "work through the tasks in order and keep the plan current").

### 2.2 The adapter trait

```rust
pub trait Adapter: Send + Sync + 'static {
    fn id(&self) -> &'static str;                              // "claude", "codex": the wire's `agent`
    fn label(&self) -> &'static str;                           // "Claude Code", "Codex CLI"
    fn caps(&self) -> Caps;                                    // §1 AP4
    fn resolve(&self, env: &EnvVars) -> Result<Launch, String>; // the exe; npm shims resolved; args always []
    fn home(&self, env: &EnvVars) -> Option<PathBuf>;          // its folder, test-guarded
    fn phase(&self, facts: &Facts) -> Option<Phase>;           // settled signals → Working | NeedsYou | Idle | None
    fn linker(&self) -> Option<Box<dyn Linker>>;               // read-only: a tab's process → its conversation
    fn transcript(&self, home: &Path, conv: &str, cwd: Option<&str>) -> Option<PathBuf>;
    fn records(&self) -> Option<Box<dyn RecordParser>>;        // lines → neutral Events (tools, edits, prompts, usage, children)
    fn watch_set(&self, home: &Path, conv: &str, transcript: &Path) -> WatchSet; // what the Spy may read
    fn resume_args(&self, mode: ResumeMode, conv: &str) -> Option<Vec<String>>;  // the only builder; None = not offered
    fn resume_check(&self, home: &Path, conv: &str, ctx: &ResumeCtx) -> Result<Checked, Refused>;
    fn isolate_args(&self, name: &str) -> Option<Vec<String>>; // its own worktree flag, or None
    fn usage(&self) -> Option<Box<dyn UsageSource>>;           // §2.7
}

pub struct Caps { link: bool, transcript: bool, children: bool, edits: bool, shell_calls: bool,
                  resume: bool, fork: bool, isolate: bool, composer: bool, usage: UsageKind, lead: LeadWords }

pub trait Linker: Send {                                       // one per adapter in use, on the LinkHub's thread
    fn track(&mut self, tab: TabProcess, home: &Path) -> Watches; // pid + start time + cwd + spawn time
    fn on_change(&mut self, what: &Changed, now: Instant) -> Vec<(SessionId, link::Change)>;
    fn deadline(&self, now: Instant) -> Option<Instant>;       // None while nothing is pending: idle costs nothing
    fn untrack(&mut self, id: SessionId);
}
```

- **Neutral events** (`agents/record.rs`): `ToolUse { id, kind: Shell | Edit | Read | Agent | Other(name), target, command }`, `ToolResult { id, error, exit }`, `FileEdit { path, cwd }`, `Prompt { hash, queued }`, `Usage { message_key, model, input, output, cache_read, cache_write }`, `RateLimit { window, used_percent, resets_at }`, `Child { id, kind, state }`, `TurnStart`, `TurnEnd { aborted }`, `Approval { waiting }`. Claude's parser produces exactly today's events, mapped one to one (Task A2's test compares the old and new outputs over every fixture).
- **An adapter is static and cheap.** The registry is a `&'static [&dyn Adapter]`. An adapter not used by a live tab has no thread, no watch and no memory beyond its static.
- **`phase` comes from the recorded rule only.** Claude's is today's `timeline::capture::phase`. A second adapter's rule comes from its recording (Task C0); until then its `phase` returns `None` and its tabs are neutral. A transcript-derived phase (`TurnStart`, `TurnEnd`, `Approval`) may refine it where the recording shows the terminal says nothing, and is labelled with its source in the tooltip.

### 2.3 The second adapter: Codex CLI

From AC §2.1 (to be confirmed by the recording, C0):
- **Start:** `codex` with no arguments, resolved from PATH.
  - The npm install puts a `codex.cmd` shim on PATH. Behind it is the package's native `codex.exe`; its exact place is a recording question (AC §6, item 3).
  - `resolve` finds that exe, as `resolve_claude` does for Claude, so no `cmd.exe` sits under ConPTY. Failing that, it starts the shim's own Node launcher with `node.exe`, never `cmd.exe`. A native install (winget, the release zip) is used as found. `KAAVA_CODEX_PATH` overrides, as `KAAVA_CLAUDE_PATH`.
- **Home:** `CODEX_HOME` from the tab's environment, else `%USERPROFILE%\.codex`; `KAAVA_CODEX_HOME` for tests; the user's real one refused in a test.
- **The link** (no pid file exists): Codex writes one rollout per session under `<home>\sessions\YYYY\MM\DD\rollout-<time>-<uuid>.jsonl`, whose first record (`session_meta`) holds the session id, the `cwd`, the start time and the CLI version. The linker watches today's (and, near midnight, tomorrow's) day folder only while a Codex tab is pending, and links a tab to a new rollout whose `cwd` is the tab's folder and whose start time is after the tab's spawn. **Two pending Codex tabs in one folder within the same 10 s are ambiguous: neither links** ("not linked": Choose conversation… opens `codex resume`'s own picker in a fresh tab). A later `/new` in a tab (a new rollout) relinks only if that tab is the only Codex tab in its folder; otherwise it unlinks honestly. The matrix is Task C2.
- **The Spy, lead only:** rollouts hold the turn's events (user messages, the model's tool calls: shell commands and `apply_patch`, their outputs, `token_count` with rate limits, turn ends). The rail shows the lead's current tool and count; no children (`caps.children = false`). `apply_patch` names the files it changes, so the radar gets `FileEdit`s.
- **The phase:** Codex's default title is a spinner plus the project while it works (`tui.terminal_title`). The idle form and an approval's (title, cursor mode) come from the recording. Until then a Codex tab is Working only while the spinner shows, and never Needs you. The rollout's turn events (`TurnStart`, `TurnEnd`, approval requests) may refine it, labelled as from the transcript. A user who turned the title off (`tui.terminal_title = null`) gets the transcript's phase, or neutral.
- **Resume:** `codex resume <id>` in a fresh tab, on a click, after the never-a-second-writer check:
  - a live Kaava Codex tab linked to that id is a writer;
  - a writer outside Kaava can't be seen, since Codex keeps no pid file, and the confirmation says so.

  Never `codex resume --last`, `--all` or `exec resume`. **Fork** (`codex fork`) is offered only once the recording shows its interactive form takes an id.
- **Isolated sessions:** `codex --worktree` (AP12), built in Codex's `worktree.rs` only, once C0 shows its naming. `worktree.rs`'s preflight (N13; no OneDrive, Dropbox or network folder) runs first, as for Claude.
- **The composer:** offered only if the recording shows bracketed paste and a settled, readable phase. Otherwise the composer skips Codex tabs with "Kaava can't tell when Codex is ready".
- **Providers:** AP5's prepared `CODEX_HOME`. **`$CODEX_HOME\.env` overwrites the environment** (AC §3.7), so a stray `OPENAI_API_KEY` there beats the profile's. Kaava checks whether that file exists, without reading it, and warns: "`.env` in this Codex folder can override the profile".

### 2.4 Launch profiles

```
Customize → Profiles                                                   (lazy chunk)
  Your environment            default · adds nothing
  Bedrock (us-east-1)         Claude Code · sets CLAUDE_CODE_USE_BEDROCK, AWS_REGION, AWS_PROFILE
  OpenRouter                  Claude Code · sets ANTHROPIC_BASE_URL, ANTHROPIC_AUTH_TOKEN (secret ●)
                                            · removes ANTHROPIC_API_KEY
  Local · Ollama              Claude Code · sets ANTHROPIC_BASE_URL=http://localhost:11434, ANTHROPIC_AUTH_TOKEN=ollama,
                                            ANTHROPIC_MODEL · removes ANTHROPIC_API_KEY
  Codex · OpenRouter          Codex CLI   · sets CODEX_HOME=<your folder>, OPENROUTER_API_KEY (secret ●)
                                            · config.toml for that folder: [Copy]
  [+ New from template ▾]  [Edit]  [Duplicate]  [Delete]
```

- **Where they live:** `state.db`, a `profiles` table (`id`, `name`, `agent`, `set` JSON of `{ name, value | secret_id }`, `unset` JSON, `created`, `updated`) and `project_profiles(project, profile_id)`. Values that are not secrets (a base URL, a region, a model name) are kept plain, as settings are (P1's policy: settings stay plain). A value the user marks secret is a key-store reference, never a value.
- **The merge** (`environment::apply(user: EnvVars, profile: &Profile, secrets: &dyn Unseal) -> EnvVars`, pure): the user's fresh environment from `CreateEnvironmentBlock` (as today), then `unset`, then `set`, names compared case-insensitively; `TERM_PROGRAM` and `TERM_PROGRAM_VERSION` are still set by `pty.rs` afterwards, as today. With the default profile, `apply` returns its input unchanged (P2).
- **Validation, not probing:** a name must be a valid Windows variable name; `PATH`, `PATHEXT`, `SystemRoot`, `ComSpec`, `USERPROFILE` and `TEMP`/`TMP` can't be set by a profile (a mistake there breaks every child process); a template's required names are checked as present. Nothing is sent anywhere.
- **The precedence warnings** come from AC §3, and are shown where they apply. They are found by reading only (file existence, or the user's settings parsed for variable *names*); nothing is written.
  - **Claude Code, a settings `env` block wins over the tab's environment** (AC §3.1). If the user's `~/.claude/settings.json` sets a name the profile also sets (`ANTHROPIC_BASE_URL`, …), the profile editor says so: "your Claude settings set ANTHROPIC_BASE_URL, which wins over this profile". The way out is the user's to take: remove it from their settings, or give the profile its own `CLAUDE_CONFIG_DIR` (sign-in and history move with it). A project's `.claude/settings.json` can do the same after Claude's trust prompt, and the tab's tooltip names it when seen.
  - **Claude Code, `ANTHROPIC_BASE_URL` alone sends the subscription credential to that host** (AC §3.1). Every template for a non-Anthropic host also sets `ANTHROPIC_AUTH_TOKEN`, and the editor refuses to save a profile that sets the URL to another host without a token: "Claude would send your Claude sign-in to this host".
  - Claude Code: `ANTHROPIC_API_KEY` in a profile moves Claude from the subscription to API billing (Claude asks once to approve the key).
  - Codex: `$CODEX_HOME\.env` overrides the environment (§2.3).
  - Gemini CLI (its own adapter): a saved auth type beats the environment, so a profile needs its own `GEMINI_CLI_HOME`. In an untrusted folder a repo `.env` can still supply a key the profile leaves unset (AC §3.7).
- **Empty versus unset:** the OpenRouter and Ollama docs set `ANTHROPIC_API_KEY=""`. Kaava's templates **unset** it instead (Anthropic's precedence puts the bearer token first), and the recording checks how an empty entry in a Windows environment block arrives (AC §6, item 4).
- **The tab:** the chip and the tab's tooltip name the profile; Customize's profile editor shows "used by 3 tabs". Editing a profile changes new tabs only; a running tab keeps the environment it started with (as any process does), and the tooltip says "started with an earlier version of this profile".
- **Restored tabs:** a shell continued after a relaunch (Phase 1 D3) gets its profile again by id; a Claude or Codex tab comes back ended, and its Resume uses its profile (AP7).

### 2.5 The key store

- **Module:** `state/secrets.rs`, beside `state/seal.rs` and `state/keys.rs`, reusing `Wrap`, `Dpapi`, `DPAPI_FLAGS` and `take`'s zeroing.
- **Table:** `secrets(id INTEGER PRIMARY KEY, name TEXT, wrapped BLOB, set_at INTEGER, used_at INTEGER)`. `wrapped` is `CryptProtectData(value, entropy = "kaava-secret-v1:" + id)`. Not under the day keys: those expire (P3), secrets must not.
- **Write-only protocol** (§4): `SecretSet { name, value }` → `SecretInfo { id, name, set_at }`; `SecretDelete { id }`; `Secrets` lists infos. The value is in one WebSocket frame on the loopback, token-authenticated connection (`server.rs`), and dropped once wrapped. The supervisor never logs a message of these kinds (the log's message filter gains them).
- **At a spawn:** `apply` asks `Unseal` for each `secret_id` the profile uses, gets the value in a buffer that is zeroed on drop (a small wrapper beside `take`; no new crate), builds the environment block, calls `CreateProcessW`, and zeroes the block. Nothing is cached between spawns (an unwrap is ~0.2 ms).
- **Redaction (AP11):** the live tabs' secret values are held, only while such a tab runs, in one in-memory `Redactor` (at most a few dozen values, checked with `memchr::memmem`; `memchr` is already in `Cargo.lock`, so it becomes a direct dependency at no build cost). Snapshot saves, timeline frames, briefs and the supervisor log pass through it before sealing or writing. Cost when no tab uses a secret: one empty check (P1).
- **What it protects against, and what not** (P §4.1's terms): other Windows users, a disk or backup read without the user's password, grep over the user's files, and Kaava's own stores. **Not**: a program running as the user (it can call DPAPI, or read the child's environment from its process block), the agent printing its environment into its own transcript, or a provider-side leak. The docs say so in those words.

### 2.6 Spy, Peek and the review for non-Claude CLIs

- **Peek** is the engine's grid: it works for every tab today, adapter or not.
- **Spy:** per `caps`: lead-only (current tool, tool count, plan when the CLI keeps one) for Codex; children only where a CLI writes them (Claude's subagents). Nothing is read for a CLI with no `records()`.
- **Collision radar:** any adapter with `caps.edits` feeds the touch index; L2 (changed under it) works for every tab whose edits are known. Isolate is offered only with `caps.isolate`.
- **Review cards:** Asked, Changes, Checks and Risks from neutral events: Asked from the last `Prompt` (text kept in memory only, as today), Checks from `shell_calls`, Changes from git as today.

### 2.7 The quota forecaster for non-Claude CLIs

| CLI | Honest source | What the meter can say |
|---|---|---|
| Claude Code | as built: the opt-in status-line samples (exact 5 h and 7 day), transcripts (est.) | unchanged |
| Codex CLI | rollouts' `token_count` events: token totals per turn and, on ChatGPT-plan sign-ins, **`rate_limits` with used percentages, window lengths and resets** (AC §2.1) | "from Codex": the plan's windows as Codex reports them, no config needed; tokens per session |
| Gemini CLI | the session file's per-message token counts (AC §2.2); quota only on screen (`/stats`) | tokens "est."; no limit numbers |
| API-key profiles (any CLI) | tokens from the transcript × the pinned price table | "est. $" per session and day; never a provider balance (AP13) |
| Local models (Ollama, LM Studio) | tokens, when the CLI records them | tokens only; no cost, no limit |

The forecaster's model takes windows per **account key** (`claude:<subscription>`, `codex:<plan>`, `api:<profile>`), so Codex's 5-hour window never mixes with Claude's.

---

## 3. Gates (P1–P12)

Measured in Task A0 (the baseline: main at this plan's branch point) and again in Task D1, with the existing harness: medians of 4 rounds, bins alternated.

| # | Gate | Budget | How |
|---|---|---|---|
| P1 | **No extra cost for Claude-only users.** The Spy plan's `spy` case and the `signals` case, no profile, no other adapter | supervisor and UI CPU within **+0.05** points of the baseline; private bytes **+≤ 256 KiB**; idle wakeups unchanged (A2, K2, `idlewake`); main bundle **+≤ 0.8 KB** gzip JS, **+≤ 0.2 KB** CSS; the Profiles editor a lazy chunk ≤ **6 KB** gzip | `ui-perf.ps1 -Case spy`, `-Case signals`, `-Case idle`; `vite build` sizes |
| P2 | **Parity.** The default profile; and a profile | default: E14 unchanged (argv `[exe]`, the environment hash a shell's); with a profile: argv still `[exe]`, the environment exactly the user's plus the profile's diff (a test that diffs the blocks); `--resume`, `--fork-session`, `--worktree` built only in Claude's modules; `resume`, `fork` and `--worktree` for Codex only in `agents/codex/resume.rs` and `worktree.rs`; `--continue`, `--session-id`, `--last`, `--all`, `latest` nowhere outside tests | `parity_claude.rs` → `parity_agents.rs` (one source test, every adapter's allow-list) |
| P3 | **Idle costs nothing, any adapter.** 8 linked Codex stand-ins at their prompt, 60 s | **0** rollout reads, **0** day-folder rescans, **0** timers armed; the Codex linker's watch exists only while a tab is pending | read counters; `idlewake` |
| P4 | **Secrets never at rest in plaintext.** A marker key in a profile used by a Claude and a shell tab, the shell printing its environment, a relaunch, a crash | **0** occurrences (UTF-8, UTF-16LE, base64) in `state.db`, `-wal`, `supervisor.log`, any snapshot or timeline frame **after unsealing**, any brief, any message to a client after `SecretSet` | `state_privacy.rs` extended (E8, A7) |
| P5 | **Secrets reach only their tab.** Three tabs: profile A, profile B, default | each tab's environment holds only its own profile's names (an env-dump stand-in); a restored shell gets its profile again and nothing else; a Resume gets the old tab's profile | `profiles_e2e.rs` with the fake agent printing its env hash and names |
| P6 | **Read-only homes.** The fake Codex home and the fake Claude folder | trees (names, sizes, write times) unchanged by linking, Spy, briefs, usage, resume checks; S5s extended to `agents/**` (no write call) | `codex_readonly.rs`; `harness.py static` |
| P7 | **One phase rule per adapter.** The shared fixture | the Rust `phase` and the TS `classify` agree on **100 %** of cases | `agent_phases.rs`; `agents.test.ts` |
| P8 | **Codex link matrix.** Task C2's cases | **0** wrong links; ambiguity is "not linked", never a guess | `codex_link.rs` |
| P9 | **Latency.** A rollout line written → the rail changed | p95 ≤ **500 ms** (A3's budget) | e2e with the fake Codex |
| P10 | **Neutral refactor.** Part A | every existing test passes with its assertions unchanged (a diff of the test files shows moves and renames only); Claude's parser's events over every fixture byte-identical before and after | `cargo test`; `pnpm test`; `agents_record_compat.rs` |
| P11 | **Old clients.** A v1 client and the current desktop built without `agents` | a Codex tab arrives as `program: "shell"` with no unknown enum value; a v1 client's every message still parses | the v1-client test extended |
| P12 | **Key store safety.** | DPAPI flags exactly `CRYPTPROTECT_UI_FORBIDDEN`, entropy per id; a wrapped secret moved to another id fails to open; no message type carries a value back (a schema test); the environment block zeroed after spawn (a test hook) | `secrets.rs` unit tests with the counting `Wrap` |

---

## 4. Protocol (additive; behind `welcome.features`)

**`FEATURE_AGENTS = "agents"`** (Tasks A5, C6):
- `ClientMsg::Agents` → `ServerMsg::Agents { list: [{ id, label, caps, installed: bool }] }`. `installed` is whether `resolve` finds the program on the user's PATH: a file check, no process started.
- `ClientMsg::SpawnAgent { agent, profile?, cwd, cols, rows }` → `SessionInfo` as `Spawn` does. `Spawn { program: claude }` stays and means `SpawnAgent { agent: "claude", profile: None }`.
- `SessionInfo` gains `agent?: string` and `profile?: { id, name }`, sent only when not the default. For a non-Claude agent, `program` is `"shell"` (AP14).
- `AgentLink` gains nothing: `conversation_id` and `cwd` are already neutral.

**`FEATURE_PROFILES = "profiles"`** (Task B3):
- `ClientMsg::Profiles` → `ServerMsg::Profiles { list: [Profile], project_defaults: [{ project, profile_id }] }`; `ProfileSave { profile }` (validated, §2.4); `ProfileDelete { id }`; `ProjectProfile { project, profile_id? }`.
- `Profile { id, name, agent, set: [{ name, value? , secret_id? }], unset: [name], used_by: u32 }`.
- `ClientMsg::SecretSet { name, value }` → `ServerMsg::SecretInfo { id, name, set_at, used_at? }`; `SecretDelete { id }`; `Secrets` → the infos. **No variant carries a value to the client** (P12's schema test).

**`FEATURE_SHELL_COMMAND = "shell_command"`** (shell profiles; approved 2026-11-29, kaava-native M7 question 4; `crates/kaava-ipc/src/shell.rs`, fixtures `shell_msgs.json`):
- `Spawn` gains `command?: { exe, args: [string] }`, with `program: "shell"` only: the tab runs that program instead of PowerShell. A program and an argument list, never one string; ConPTY's command line quotes each argument as the MSVC runtime parses it. Absent: exactly as before, and a client sends it only to a supervisor that lists the feature (an older one would start PowerShell).
- The supervisor refuses (`error`, nothing started): a command beside `program: "claude"`; a program that is Claude Code (by path or on PATH: **refused, not turned into a Claude tab**, which starts only by its own path, exactly as typed); an empty program, a control character, more than 64 arguments or one over 2 KiB; a program that is neither an absolute path to a file nor a bare name found on the tab's PATH (`.exe`, then `.com`); a batch file (`cmd.exe` parses its arguments again: `cmd.exe /c` it instead). The tab is a shell named for its program (`S03 · cmd`); its row's program is `shell_command`, so a restored one is never continued as PowerShell.
- `Profile` gains `shell?: { command, cwd?, icon?, color? }` (a profile of `agent: "shell"` only; migration 0025). The client sends its command in the `spawn` the user clicks: a profile's id alone never starts a command (Start from phone included).
- `ClientMsg::ShellSuggestions` → `ServerMsg::ShellSuggestions { list: [{ name, source: windows_terminal | detected, command, cwd?, icon?, color? }] }`: Windows Terminal's profiles from its `settings.json` (read only; its `commandline` split once by Windows' rules), then `cmd.exe`, PowerShell, `wsl.exe` and Git Bash found installed. No other app's config is written, no registry touched.
- The bridge refuses both (as it refuses every `spawn`): the phone never chooses a program for the PC.

Every message gets fixtures, contract tests both ways, and the v1-client test.

---

## 5. Conventions

As the radar plan (§5): scratch state and agent homes (`KAAVA_TEST=1`, `KAAVA_CLAUDE_CONFIG_DIR`, `KAAVA_CODEX_HOME`), `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-agents-target"`, tests that fail first and are mutation-checked. **No real CLI** except the recording H-P1, with the user's OK. A fake Codex (`fake_codex.rs`, beside `fake_claude.rs`) writes rollouts from fixtures, sets a title as the recording shows, and prints its argv and environment names.

---

## 6. Tasks

### Part A: Claude behind the seam (no behaviour change)

#### Task A0: Baseline
**Files:** this plan ("Baseline"). **Built:** P1's baseline (the `spy`, `signals`, `idle` cases; private bytes; the bundle). **0.5 h** (+ ~1 h wall clock of measuring, serialized with other plans).

#### Task A1: The trait, the registry, and Claude's `resolve`, `home`, `phase`
**Files:** `agents/mod.rs` (trait, `Caps`, registry), `agents/claude/adapter.rs` (the impl, delegating), `programs.rs` (`spawn_spec` calls `resolve`), `timeline/capture.rs` (`phase` moves to Claude's adapter; `capture` takes `Option<Phase>` from the caller), `session.rs` (its four `phase` calls through the session's adapter).
**Tests:** P10; a shell session's phase is `None` (today it runs Claude's rule: a shell whose title starts with a glyph and a space would read as Working. A changed behaviour, called out: it fixes a latent false Working); E14 unchanged.
**Mutants:** a shell given Claude's rule; `resolve` returning the `.cmd` shim. **1.5 h.**

**As built (A1, lane AP-A):**
- `agents/mod.rs`: the `Adapter` trait (`id`, `label`, `program`, `caps`, `resolve`, `home`, `phase`; A2–A4 add the rest), `Caps` (with `UsageKind`, `LeadWords`), `Launch { exe, args, warning }`, `Phase` (moved here from `timeline::capture`, which re-exports it, so every `timeline::capture::Phase` path still holds), the registry `ADAPTERS` (Claude only), `adapter(id)`, `for_program(Program)` (none for a shell), `phase(program, facts)`, and `guard_home` (Claude's `allowed`, shared; `claude/mod.rs` keeps it under its old name).
- `agents/claude/adapter.rs`: `Claude` / `CLAUDE`, delegating: `resolve` → `programs::claude_program` (unmoved, now `pub(crate)`: AP-B edits `programs.rs` too, so nothing moved out of it), `home` → `claude_dir`, `phase` → Claude's title/cursor rule, moved from `timeline::capture::phase` with its test (`the_phase_is_read_as_the_desktop_reads_it`, body unchanged).
- `programs::spawn_spec`: an agent's arm calls `for_program(program)?.resolve(env)`; a shell is unchanged.
- `session.rs`: the four phase reads (the timeline's trigger, the composer's `recipient`, `spinning`, Isolate's idle) go through `agents::phase(program, facts)`; the two tab labels through `Adapter::label`.
- **The one behaviour change, tested:** `a_shell_tab_keeping_a_timeline_has_no_turns_and_no_needs_you` (session.rs): a shell tab whose project keeps shells' timelines, titled `⠐ build` then `✳ build` with its cursor hidden, takes **no** frame for either (it took a turn end and a Needs you before), while its prompt and exit frames are still taken; the same bytes in a Claude tab still take both. `a_claude_tab_gets_claudes_rule_and_a_shell_none` is the unit half.
- **Mutants (run by hand, each killed):** a shell given Claude's rule (`agents::phase` asking `ADAPTERS[0]` whatever the program): both tests above fail; `resolve_claude` handing back `claude.cmd` instead of the exe it wraps: `resolve_sees_through_the_npm_shim_and_adds_no_argument` and `npm_shim_resolves_to_the_native_exe_it_wraps` fail.

#### Task A2: Neutral records and the tailer split
**Files:** `agents/record.rs` (events), `agents/tail.rs` (the tailer from `claude/tail.rs`), `agents/claude/records.rs` (Claude's parser), `agents/clock.rs`, `agents/transcript.rs`; `spy.rs`, `checks.rs`, `receipts.rs`, `brief.rs`, `radar`, `usage/reader.rs` read neutral events.
**Tests:** `agents_record_compat.rs`: every fixture under `tests/fixtures/` parsed old and new, byte-identical events; all Spy, radar, receipts, brief and usage tests unchanged.
**Mutants:** an event dropped in the mapping; a `FileEdit` cwd lost. **2 h.**

**As built (A2, lane AP-A):**
- `agents/record.rs`: the neutral vocabulary, moved from `claude/tail.rs` unchanged: `Event` (as today's: `ToolUse`, `ToolResult`, `TaskNotification`, `Compacted`, one to one; the plan's fuller list waits for a second parser to need it), `AgentCall`, `Todos`, `FileEdit`, `Prompt`, `prompt_hash`, `Batch`, `cap_line`, `TARGET_CAP`.
- `agents/tail.rs`: the neutral tailer (`Tail`: offsets, read then close, `\n` only, a torn line held, identity, the first-read cap, its counters), with a `RecordParser` trait (`line(file, line, out) -> Parsed`, `restart()`); `Tail::with_parser`. `open_shared`, `file_identity`.
- `agents/claude/records.rs`: Claude's parser, moved unchanged (`NEEDLES`, `PROMPT_NEEDLES`, `EDIT_TOOLS`, `wanted`, `events`, `file_edits`, `prompts`, `runs`, `parse_record`); `ClaudeRecords` holds what a file's lines carry (its conversation, the last `cwd`, open shell calls). `Tail::new(path, session)` is defined here: a tail with Claude's parser, so every existing caller and test keeps its call.
- `agents/clock.rs`, `agents/transcript.rs`: moved (`git mv`) from `claude/`, unchanged; `claude/mod.rs` re-exports both by their old paths.
- `claude/tail.rs` is now only re-exports (every `agents::claude::tail::…` name still resolves) plus its own tests, unchanged. `spy.rs`, `receipts.rs`, `checks.rs` and `usage/reader.rs` import the neutral modules.
- The trait gains `transcript(home, conv, cwd)` and `records(conv)`; the brief finds its transcript through the session's adapter (none for a shell, as before: a shell has no link).
- **P10's compat test:** `tests/agents_record_compat.rs` against `tests/fixtures/agent-records/claude.golden.txt`, written by the same test from the code **before** the split (`KAAVA_BLESS_RECORDS=1`): for every `.jsonl` fixture, the free functions' output and a `Tail`'s batches (whole, and in two appends cut mid-line), counters included. Byte-identical after the split.
- **Mutants (each killed):** the `Compacted` event dropped (compat: line 402 differs); a `file-history-delta`'s `cwd` lost (line 403); the tailer not forwarding a restart to its parser: survived every existing test (a gap from before the split), so `agents::tail::tests::the_parser_gets_whole_lines_and_each_restart` was added and kills it.
- Not done here: `usage/*` still reads Claude's `usage::record::Record` in `Batch::usage` (the `UsageSource` per adapter is §2.7's, Part C).

#### Task A3: The `Linker` and the Spy's watch set
**Files:** `agents/link.rs` (trait), `agents/claude/watch.rs` (`PidWatch` implements it), `session.rs` `LinkHub` (a linker per adapter in use, created at that adapter's first tab), `agents/spy_watch.rs` (neutral hub) and `Adapter::watch_set` for Claude.
**Tests:** L1–L18 and S1–S15 unchanged; A2 (idle) unchanged; no linker exists with no agent tab (a counter). **1.5 h.**

**As built (A3, lane AP-A):**
- `agents/link.rs`: `Linker` (`track(tab, home, known)`, `untrack`, `on_status`, `reads`, `stop`), `TabProcess { id, pid, proc_start, spawned }`, and the neutral `Change`, `Report`, `AtPrompt`, `OnStatus` (moved from `claude/link.rs` and `claude/watch.rs`, which re-export them). The trait's shape follows `PidWatch` as built (a linker with its own thread, woken by its own watch), not §2.2's `on_change`/`deadline` sketch: driving every linker from the hub's thread would have changed how Claude's links are timed, which Part A must not.
- `claude/watch.rs`: `Arc<PidWatch>` implements `Linker`; the `Link::new` / `Link::linked` choice (L7, a Resume linked from the start) moved into its `track`, unchanged.
- `Adapter::linker(report, at_prompt)` (Claude's makes a `PidWatch`) and `Adapter::watch_set(home, conv, transcript) -> WatchSet { folder, children }` (Claude's: the transcript's project folder and `<id>/subagents/`). The Spy's `Reader` takes its watched folder and its children's folder from Claude's `watch_set`.
- `session.rs` `LinkHub`: no `PidWatch` field; a list of linkers, one per adapter, made by `LinkHub::linker(agent)` at that adapter's first linked tab (its statuses wired to the Spy and the radar as before). `spawn_linked` follows a tab whose adapter has `caps.link` (Claude), its folder from `Adapter::home`. Exit, `Drop` and `pid_file_reads` go over the linkers made. `SessionManager::linkers()` counts them.
- **Not moved:** `SpyHub`, its debounce and coalescing, and `classify` stay in `claude/spy_watch.rs`. Splitting them before a second record source exists would be a move with nothing to check it against; C3 does it with Codex's rollouts beside Claude's.
- **Tests:** `tests/agents_linkers.rs` (an in-process supervisor, the fake Claude): no linker and no pid-file read before any tab and with a shell tab; the first Claude tab makes one and links; a second shares it. `the_watch_set_is_the_project_folder_and_the_conversations_subagents` (adapter.rs).
- **Mutants (each killed):** a linker made at the hub's start (`a linker before any tab`); a linker per tab (`a second linker for the same adapter`); Claude's children folder without the conversation's id (the unit test, and `claude_spy_e2e::the_spy_live`).

#### Task A4: Resume, isolate and the parity guard per adapter
**Files:** `agents/claude/resume.rs`, `worktree.rs` behind `resume_args`, `resume_check`, `isolate_args`; `repo/isolate_preflight.rs` (N13 and the `.gitignore` consent, moved); `tests/parity_agents.rs` (from `parity_claude.rs`: a table of each adapter's allowed flags and their one module).
**Tests:** E13, E14, X7 unchanged; the guard fails on a `--last` or `latest` anywhere. **1 h.**

**As built (A4, lane AP-A):**
- `agents/mod.rs`: `ResumeMode`, `ResumeCtx { link_cwd, start_cwd, alive }`, `ResumeRefused`, `ResumeChecked` (moved from `claude/resume.rs`, which re-exports them as `Mode`, `Refused`, `Checked`), and the trait's `resume_args(mode, conv)`, `resume_check(home, conv, ctx)`, `isolate_args(name)`. Claude's delegate to `resume::args`, `resume::check` and `worktree::args`, which stay the **only** builders of `--resume`, `--fork-session` and `--worktree`.
- `session.rs`: Resume, Fork and Choose build their argv and run their checks through `SessionManager::resumer(id)`: the tab's adapter if it resumes, else the first that does (a shell's Choose conversation… still opens Claude's picker, as before). An isolated session's flag comes from its adapter's `isolate_args`.
- `repo/isolate_preflight.rs`: N13's neutral checks (`is_network`, `synced`), moved from `worktree.rs` unchanged; `worktree.rs` imports them, so its tests are untouched. The `.gitignore` consent stays in `worktree.rs`: its rule names Claude's own folder (`.claude/worktrees/`).
- `tests/parity_agents.rs`, beside `parity_claude.rs` (kept, unchanged): a table of each adapter's flags and the one module that may build each; `--continue`, `--last`, `--all`, `"latest"` and `--session-id` in no code; every adapter in `ADAPTERS` must have a row, and what its `resume_args`/`isolate_args` build at run time must be only its row's flags. A self-test shows the scan catches a `--last`, a `latest` and a stray flag, and skips comments, names and tests.
- **Mutants (each killed by `parity_agents.rs`; `parity_claude.rs` passed both):** Claude's `resume_args` appending a `--last` assembled at run time (`format!("--{}", "last")`, no literal to scan): `every_adapter_has_its_row_and_builds_only_its_rows_flags`; a `"latest"` literal in `programs.rs`: the source scan.
- `the_seams_resume_and_isolate_flags_are_exactly_claudes` (adapter.rs) pins the seam's argv to E13's and X7's.

#### Task A5: Capabilities on every surface, and the shared phase fixture
**Files:** `compose.rs`, `radar/isolate.rs`, `review/mod.rs`, `timeline/store.rs` read `caps`; `kaava-ipc` `FEATURE_AGENTS`, `Agents`, `SessionInfo.agent`; `apps/desktop/src/state/agents.ts` (caps, `detect` by `agent`), `protocol.ts`; `tests/fixtures/agent-phases/claude.json` (from the signals research's cases), read by `agent_phases.rs` and `agents.test.ts`.
**Tests:** P7, P11; the composer's and Interrupt's matrices unchanged. **1.5 h.**

**As built (A5, lane AP-A):**
- **Caps on the supervisor's surfaces:** `compose::check` and `compose::interrupt` ask `caps.composer` (the refusal keeps its wire name, `not_claude`); `radar::isolate::check` asks `caps.isolate`; `review::spy_changed` asks `caps.transcript`; `timeline::store::project_keeps` reads the agents' column for any adapter's tab. Each gives exactly what the `Program::Claude` test gave, since Claude is the only adapter.
- **The shared fixture (P7):** `tests/fixtures/agent-phases/claude.json` (16 cases from the signals research's rule: each spinner form, the idle glyph, a permission, the trust dialog, no space, a lone glyph, a leading space, a digit, an empty title, nothing said), read by `tests/agent_phases.rs` (every adapter in `ADAPTERS` must have its file; `Adapter::phase` gives each case) and `apps/desktop/src/state/agents.test.ts` (each desktop adapter's `classify` gives the same).
- **A drift the fixture found, kept as it is** (its `known_drift`, each side held to its own answer): with **no title yet but the cursor known**, the supervisor says nothing (`None`: the composer's Starting), while the desktop reads the cursor alone (`waiting` or `idle`). Part A changes no behaviour, so neither rule moved; picking one is a later task's (it would change what a fresh Claude tab shows before its first title).
- **The desktop:** `AgentAdapter.caps` (`AgentCaps`: link, transcript, children, composer, isolate), set on `CLAUDE`, and `capsOf(program)`. The desktop's own Claude-only checks (`program === 'claude'` in Rail, ReviewCard, ReviewSlot, compose, main) are left as they are: with one adapter they are the same test, and each change costs main-bundle bytes (0.6 KB of headroom). C6 moves them to `capsOf` when a second adapter makes the difference visible. Main JS 179.36 / 180 KB.
- **Not built here, on purpose: `FEATURE_AGENTS`, `ClientMsg::Agents`, `SessionInfo.agent`.** `features()`'s exact list is asserted by existing tests (`server.rs`, `server_e2e.rs`), and every `SessionInfo { .. }` literal in the tests would need the new field: both would change existing tests beyond imports, which Part A's bar forbids, and with Claude the only adapter neither says anything a client can't already tell from `program`. They come with C6 (or B3's `SpawnAgent`), with their fixtures and the v1-client test (P11).
- **A `cargo mutants` pass over the seam** (`agents/mod.rs` and `agents/claude/adapter.rs`, binders' `NoHome` left out; tests: the lib's, `parity_agents`, `parity_claude`, `agent_phases`, `agents_linkers`, `agents_record_compat`): 49 mutants, 35 caught, 12 unviable, 2 missed, both `Claude::transcript` (`None`, `Some("")`), reached by those tests only through the brief's e2e. `the_seams_transcript_is_found_by_its_id` was added and kills both.
- **Mutants (each killed):** Claude's `caps.composer` false (5 of the composer's matrix tests fail); `caps.isolate` false (Isolate's check test); the idle glyph `✳` read as a spinner in the Rust rule (`agent_phases.rs`: "idle at the prompt") and in the desktop's `SPINNER_TITLE` (`agents.test.ts`: the same case).

### Part B: Launch profiles and the key store

#### Task B1: Profiles, their store and the merge
**Files:** `state/profiles.rs` (tables, a migration), `environment.rs` (`apply`, pure, and the validation), `programs.rs` (`spawn_spec` takes a profile).
**Tests:** the default profile returns the block unchanged (P2); set, unset, case-insensitive names; refused names; a secret reference without its secret refuses the spawn with the profile's name ("OpenRouter's key is missing"), never starts the agent without it.
**Mutants:** `set` appended instead of replacing (two `Path`-like entries); `unset` ignored; the default profile adding `TERM_PROGRAM` twice. **1.25 h.**

**As built (B1, lane AP-B):**
- **The model** is `kaava_ipc::profiles::Profile { id, name, agent, set: [ProfileVar { name, value? , secret_id? }], unset, used_by, overridden }` (the wire's and the store's), with `YOUR_ENVIRONMENT = "default"` meaning no profile. `agent` is one of `claude`, `codex`, `qwen`, `opencode`, `shell`; it picks warnings and templates only, and any tab may use any profile.
- **The merge**, `environment::apply(user, Option<&Profile>, &dyn Unseal) -> Applied { env, secrets }`, is pure apart from the `Unseal`:
  - `None` returns the block untouched.
  - Every key is unsealed first, so a refused spawn merges nothing. A key that does not unseal refuses the spawn with "OpenRouter's key is missing" or "… can't be read on this sign-in". The agent is never started without it.
  - Then a user entry is removed if its name, compared without case, is unset or set, and the set entries are appended. A replaced user value is zeroed.
- **`SecretValue`** zeroes itself on drop, and its `Debug` shows nothing. `zero_env` zeroes an environment's values in place, through `OsString::into_encoded_bytes`, so no copy is made.
- **`environment::validate`** checks a profile:
  - a Windows name of 1 to 128 bytes, with no `=`, no control character and no space at either end;
  - no name twice, compared without case, and no name both set and removed;
  - each variable has a value or a key, not both, and a value has no NUL and is at most 8 KB;
  - at most 64 variables;
  - the reserved names: `PATH`, `PATHEXT`, `SystemRoot`, `ComSpec`, `USERPROFILE`, `TEMP`, `TMP`; also `TERM_PROGRAM`, `TERM_PROGRAM_VERSION` and `COLORTERM`, which `pty.rs` sets; and `KAAVA_*`, which picks the programs a tab runs;
  - AC §3.1: an `ANTHROPIC_BASE_URL` whose host is not `anthropic.com` or a host under it is refused (`sign_in_to_host`) unless `ANTHROPIC_AUTH_TOKEN` or `ANTHROPIC_API_KEY` is set too.

  A refusal names variables, never a value.
- **`programs::spawn_spec_profiled`** (and `resume_spec_profiled`) resolves the program from the user's own environment, then applies the profile. A profile never changes which program starts, its arguments or its folder. `spawn_spec` is this with no profile, so E14 is unchanged.
- **The store** is migration `0008_profiles.sql` (step 7):
  - `profiles(id, name, agent, set_json, unset_json, created_at, updated_at)`;
  - `project_profiles(project, profile_id → profiles ON DELETE CASCADE)`, keyed by the folder as `projects.path` is;
  - `sessions.profile_id` and `profile_name`, with no foreign key, so a deleted profile's tabs still name it.

  `state/profiles.rs` holds `list`, `get`, `save` (a new UUID for an empty id; at most 64 profiles), `delete`, `project_default`, `set_project_default`, `project_defaults`, `session_profile` and `session_profile_of`.
- **Tests:** the default returns the block unchanged; set, unset, case and a second spelling; a name added; a missing key and an unreadable key refuse; zeroing; validation and its limits, at the limit and one past; the sign-in rule over six hosts; the profiled spec against the spec built before any profile code; the store's round trip, its bound and the cascade.
- **Mutants, all killed:**
  - `set` appended instead of replacing;
  - `unset` ignored;
  - the default profile adding `TERM_PROGRAM`;
  - a missing key starting the agent without it;
  - names compared with case;
  - reserved names allowed;
  - the sign-in rule off;
  - Anthropic's host matched by "contains";
  - the profiled spec adding an argument. This one first **survived**: the test compared against `spawn_spec`, which runs the same code. It now compares against the spec built before any profile code;
  - the cascade dropped.

#### Task B2: The key store and the redactor
**Files:** `state/secrets.rs`, `state/redact.rs`; the snapshot saver, `timeline/store.rs`, the brief and the log writer pass through the redactor; `pty.rs` zeroes the block after the spawn.
**Tests:** P4, P12; a secret survives a relaunch and a day-key expiry; a second Windows profile (the counting `Wrap` failing to unwrap) gives "the key can't be read on this sign-in" and refuses the spawn.
**Mutants:** one shared entropy; a log line before redaction; the block not zeroed; a value in `SecretInfo`. **2 h.**

**As built (B2, lane AP-B):**
- **`state/secrets.rs`**, migration `0009_secrets.sql` (step 8): `secrets(id INTEGER PRIMARY KEY AUTOINCREMENT, name, wrapped, set_at, used_at)`.
  - The id is never reused: a profile names a key by its id.
  - `set` inserts the row first for its id, then wraps with `Wrap::protect(value, "kaava-secret-v1:<id>", DPAPI_FLAGS)`, all in one transaction. It refuses an empty or over-long name, a value of 0 bytes, over 4 096 bytes or with a NUL, and a 65th key. A refusal never quotes the value.
  - `unseal` answers a `SecretValue` and sets `used_at`. It reads a missing row as `Missing`, and a DPAPI refusal or non-UTF-8 as `Unreadable`, which a spawn turns into "… can't be read on this sign-in". DPAPI's buffer is zeroed by `seal::take`, the copy here by `zero_bytes`.
  - The `Wrap` is the day keys' own (`Keys::wrap`, `Db::wrap`), so tests use the same counting stand-in.
- **`state/redact.rs`, the redactor:**
  - It holds the keys of live tabs. `hold` answers a token, `release(token)` lets go and zeroes the forms.
  - Each key is looked for in three forms: UTF-8, its JSON-string form when that differs, and UTF-16LE.
  - A key is masked char for char with `•`, so a masked screen keeps its columns and a frame's runs their widths.
  - Keys under 8 bytes are not looked for.
  - With nothing held, a check is one atomic load and borrows its input.
- **What passes through the redactor:**
  - `Db::seal`, for every sealed kind: titles, command lines, labels, briefs and plan versions;
  - `snapshots::store`, before compression;
  - `timeline::frame::seal`, run by run, before encoding;
  - the log. `redact::LogFilter`, installed by `main` for `run`, swaps stderr (the launcher's `supervisor.log`) for a pipe. One thread reads it and writes each line to the file with keys masked; it blocks in `ReadFile` while nothing is logged. Dropping the guard puts the file back and waits, bounded at 2 s, for the last lines.
- **Zeroing:**
  - `conpty::spawn` zeroes the environment block right after `CreateProcessW`, whether it worked or not. A test hook, `conpty::BLOCKS_ZEROED`, counts each block that reads all zero afterwards.
  - `Command` and `SpawnSpec` zero their environments' values on drop, so a SpawnSpec field can no longer be moved out (two tests now clone).
- **Tests:**
  - DPAPI flags exactly `CRYPTPROTECT_UI_FORBIDDEN`, and the entropy per id, seen through the counting `Wrap`;
  - a real DPAPI round trip; a wrapped key moved to another id reads as `Unreadable`;
  - another sign-in (the counting `Wrap` refusing) reads as `Unreadable`, a deleted key as `Missing`;
  - the key is in neither `state.db` nor its `-wal` (UTF-8 and UTF-16LE), and an id is never reused;
  - the limits, at the limit and one past;
  - a key survives a relaunch and 30 days of expiry;
  - every form masked until release, and the masking keeps the JSON valid;
  - two tabs' keys held apart; 7 and 8 bytes;
  - the log pump over a real pipe into a real file, with a key split across two writes;
  - a saved screen (also audited), a frame (its widths kept), a brief and a title, each masked while held and stored as they are once released;
  - the block zeroed and the child still getting its variable (`pty_session.rs`).
- **Mutants, all killed:**
  - one shared entropy;
  - a log line written before redaction;
  - the block not zeroed;
  - a screen, a frame, or the seal itself (brief, title) unmasked;
  - `release` keeping the key;
  - `MIN_LEN` off by one;
  - an unreadable key read as missing;
  - a value one byte too long accepted;
  - no JSON form;
  - a fixed mask instead of char for char;
  - `AUTOINCREMENT` dropped, so an id comes back;
  - B1's surviving mutant again, killed now.

  "A value in `SecretInfo`" is B3's, a schema test over the wire types.
- **Not yet:** nothing holds a key until B3 starts tabs with profiles. B3's e2e test runs the whole of P4 and P5.

#### Task B3: The `profiles` messages, `SpawnAgent` and Resume's profile
**Files:** `kaava-ipc` (`FEATURE_PROFILES`, the messages, fixtures, contract tests), `server.rs`, `session.rs` (a tab's `profile_id` in its row; Resume and Fork reuse it; a deleted profile refuses).
**Tests:** P5; the contract tests both ways; the v1 client. **1 h.**

**As built (B3, lane AP-B):**
- **The wire**, behind `FEATURE_PROFILES` (listed only with `state.db`):
  - Client messages:
    - `profiles`;
    - `profile_save { profile }`, answered by `profile_saved { id }` then `profiles`, or by `profile_refused { reason, message }`;
    - `profile_delete { id }` and `project_profile { project, profile_id? }`;
    - `secret_set { name, value }`, answered by `secret_saved { secret }` then `profiles`. `value` is `SecretText`: `Debug` shows `SecretText(..)`, and it is zeroed on drop;
    - `secret_delete { id }`;
    - `profile_templates`;
    - `profile_folder { profile_id, template_id }`, answered by `profile_folder_made { profile_id, path }`.
  - `profiles` carries `{ profiles, project_defaults, secrets }`. The plan's separate `secrets` reply is folded into it, so every change answers with one whole state.
  - Fields added, all optional: `profile` on `spawn`, `spawn_isolated` and `resume_agent`; `SessionInfo.profile: { id, name }`.
  - A new refusal: `ResumeRefusal::ProfileGone`. It is sent only for a tab that started with a profile, so a client that knows no profiles never sees it.
  - Fixtures are in `fixtures/profiles_msgs.json` (13 client, 8 server), tested both ways in `profiles_contract.rs`.
  - The contract tests also check P12's schema (`SecretInfo` has exactly four fields; no server fixture holds a value or the fixture key; `SecretText`'s `Debug`), and a v1 client: `profile` is ignored, and a spawn without it serializes as before.
- **Spawn path** (`crate::profiles`, `server.rs`, `session.rs`):
  - `choose(choice, cwd)` picks the tab's profile. `"default"` means Your environment; an id names a profile, and an unknown id is refused, never silently none; absent means the project's default for that folder.
  - `spawn_spec_profiled(…, &StoreSecrets)` unseals each key on the state thread for that spawn only.
  - `spawn_with`, `spawn_isolated_with` and `reopen_with` take a `Launch { profile, keys }`. `spawn_linked` holds the keys in the redactor before the process starts and records the tab's `profile_id` and `profile_name`.
  - `record_exit` releases the hold with a `store.submit` queued after the last screen and frame are sealed. A spawn that fails to start releases it at once.
  - **The marked hook:** `server.rs`'s `Spawn` arm is the place lane AP-A's `SpawnAgent { agent, profile }` goes. It runs the same `choose_profile`, `spawn_spec_profiled` and `spawn_with`.
- **Resume, Fork and Isolate reuse the tab's profile (AP7).** If the profile has been deleted:
  - `resume_check` and `resume_agent` answer `profile_gone`;
  - `resume_agent { profile }` resumes with the user's choice;
  - Isolate is refused with an error naming the profile.
- **Restored tabs:** a restored tab gets its profile back from its row. Reopen continues a shell with its profile again, by id, and refuses if the profile is gone.
- **Briefs:** a brief (`masked_brief`) is masked with the live keys plus its own tab's profile keys, unsealed again, since an ended tab holds none. That covers a key the agent printed into its own transcript.
- **The settings warning (Q13):** `profiles` lists, per Claude profile, `overridden`: the names the profile sets that the user's Claude `settings.json` also sets in its `env` block.
  - It reads the file Claude would use with that profile: its own `CLAUDE_CONFIG_DIR` if it sets one, else `claude_dir`, which is test-guarded.
  - It parses the `env` object's keys only, from a file of at most 64 KiB, and writes nothing.
- **Parity:** `parity_claude.rs` gains a test that `spawn_spec_profiled` resolves the user's spec before `environment::apply` and that no profile module touches an argument. The e2e test checks the live argv.
- **`profiles_e2e.rs`** (the fake Claude with a new `env-dump` sidecar and a `say-env` command; real PowerShell for shells):
  - **P5:**
    - three Claude tabs (profile A with the marker key, profile B, none): the key reaches only A;
    - A's and B's environment names are exactly the user's (tab D's) plus their own diff;
    - Your environment hashes the same as no profile;
    - a project's default applies, and Your environment overrides it;
    - Resume reuses A's profile, `--resume` with no `--continue`;
    - after a delete, `resume_check` and `resume_agent` refuse `profile_gone`, and `profile: "default"` resumes without the key;
    - a shell continued after a relaunch has its profile, and so its key, again.
  - **P2:** each profiled tab's argv is `[claude]`.
  - **P4:** the marker is printed by the fake Claude, by a shell, and said into the agent's own transcript. It is then found in none of these, as UTF-8, UTF-16LE or base64: `state.db`, `-wal`, `-shm` and `supervisor.log`; every saved screen, timeline frame and kept brief, unsealed through the library; any reply after `secret_set`; the brief sent, both live and after the tab ended. This held through a relaunch. The masked text is seen (`the token is •…`, `before •…`, `after •…`), so the scan has something to look at.
- **Mutants, all killed:**
  - Resume ignoring the tab's profile;
  - a deleted profile resuming silently;
  - Your environment not honoured;
  - the redactor never holding a tab's keys;
  - keys released before the last save;
  - the brief not masked;
  - a continued shell without its profile;
  - a restored tab forgetting its profile;
  - the project default ignored;
  - a key in a `Debug`;
  - a profile adding an argument (parity);
  - one profile applied to every tab.

#### Task B4: The UI: Customize → Profiles, the New tab menu, the chip
**Files:** `apps/desktop/src/ui/Profiles.tsx` (lazy), `ui/Customize.tsx`, the new-tab menu (`launchers` per adapter and profile), the tab chip and tooltip, the project's default.
**Tests:** a secret field never re-renders a value (it shows "set · 26 Nov"); the diff preview; P1's bundle sizes. **2 h.**

**As built (B4, lane AP-B):**
- **Customize → Profiles…** is shown only when the welcome lists `profiles`. It opens `ui/Profiles.tsx`, a lazy chunk of **3.3 KB** gzip, with `profiles.css?inline` through `adoptCss`. It handles its own messages: main.ts hands it every control message its own parse doesn't know, as for binders.
- **The sheet:**
  - "Your environment · default · adds nothing" comes first, then each profile with its agent, its diff, "used by N tabs" and the Claude settings warning;
  - each profile has **New tab** (a Claude tab, or a shell for a `shell` profile), **Edit**, and **Default here** for the shown project;
  - **New from template** lists DeepSeek first, with "waits for Codex CLI" where it applies, then an empty profile.
- **The editor:**
  - name, agent, variables and removals, and the diff preview (AP6);
  - a key field is a password input. **Set key** sends `secret_set` once, clears the field at once, and from then on shows "key set · 26 Nov";
  - a template's config shows its exact text, with **Copy** and **Make the folder** (Q15) once the profile is saved;
  - refusals are shown as the supervisor words them.
- **Shells:** a shell started with a profile that holds a key asks once, "This shell and everything it runs can read the profile's key", remembered in `localStorage`, behind try/catch.
- **In the main bundle (+0.25 KB gzip; 179.64 of 180 KB):**
  - `profilesLink`;
  - `msg.spawn`'s optional `profile` and `actions.spawn(…, profile)`;
  - `SessionInfo.profile` checked, and `profile_gone` in the refusals;
  - the tab's profile chip (the worktree chip's class), with "Launch profile: <name>";
  - Resume's `profile_gone`, which asks "Resume it with your own environment?" and resumes with `profile: "default"`.
- **Not built:** per-profile rows in the New-tab menu. New tabs with a profile start from the Profiles sheet, and a project's default applies to every new tab there.
- **Tests (`Profiles.test.tsx`, over the shared fixture):**
  - the diff words;
  - the key words;
  - the fixture taken whole and malformed messages refused;
  - a template becomes a draft;
  - the sheet asks for its data, lists, and warns;
  - a key is sent once, its field cleared, then shown as "key set ·", the value never in the DOM, and saved by id;
  - New tab passes its profile;
  - no row without the feature;
  - the main protocol reads `profile` and `profile_gone`, and `msg.spawn` matches the fixture.

  K7 lists `ui/Profiles.tsx` among the lazy modules.
- **Mutants, all killed:**
  - the key field keeping the key;
  - a malformed message taken;
  - the row without the feature;
  - the diff hiding a key;
  - New tab without its profile;
  - the key saved by value;
  - the protocol refusing a profiled session.

#### Task B5: Templates and their docs
**Files:** `crates/kaava-supervisor/src/profiles_templates.rs` (names, notes, doc URLs from AC §3, and the Codex templates' `config.toml` texts for Copy), `docs/hands-on/profiles.md`.
**Tests:** each template's names match AC §3's table (a test over the doc's table). **0.5 h.**

**As built (B5, lane AP-B):**
- **`profiles_templates.rs`** holds `TEMPLATES`, 15 in all, with **DeepSeek first** (the user's Q13).
  - Each template is `{ id, name, agent, doc, set: [(name, Plain | Edit | Secret | Folder)], unset, notes, config?, waits?, sections }`.
  - `wire()` gives the wire's `ProfileTemplate`, with `TemplateVar { name, value?, edit, secret, folder }` and `TemplateConfig { file, text }`, in `kaava-ipc`.
- **Claude Code (usable now):**
  - **DeepSeek** sets:
    - `ANTHROPIC_BASE_URL=https://api.deepseek.com/anthropic`, with no `/v1`;
    - `ANTHROPIC_AUTH_TOKEN`, a key;
    - `ANTHROPIC_MODEL` and `ANTHROPIC_DEFAULT_OPUS_MODEL`, both `deepseek-v4-pro`;
    - `ANTHROPIC_DEFAULT_SONNET_MODEL`, `ANTHROPIC_DEFAULT_HAIKU_MODEL` and `CLAUDE_CODE_SUBAGENT_MODEL`, all `deepseek-flash`.

    It removes `ANTHROPIC_API_KEY`. The model names are examples the user may change.
  - The others are Anthropic API key, Amazon Bedrock, Google Vertex AI, Microsoft Foundry, OpenRouter, Local · Ollama and Local · LM Studio, each as AC §3 documents.
- **Waiting for their adapters** (`waits`):
  - Codex · DeepSeek, OpenRouter, Bedrock, Ollama and LM Studio. Each sets `CODEX_HOME` to the profile's own folder, with a `config.toml`. DeepSeek's names its key with `env_key = "DEEPSEEK_API_KEY"`, never `experimental_bearer_token`: no file holds a key.
  - Qwen Code · DeepSeek (`OPENAI_BASE_URL=https://api.deepseek.com`, `OPENAI_API_KEY`, `OPENAI_MODEL=deepseek-flash`).
  - OpenCode · DeepSeek (`OPENCODE_CONFIG_CONTENT` naming the built-in provider and `{env:DEEPSEEK_API_KEY}`).
- **DeepSeek's doc, checked on 2026-11-27,** is https://api-docs.deepseek.com/quick_start/agent_integrations/claude_code. The plan's `guides/agent_integrations/claude_code` now answers 404.
  - Its model ids are `deepseek-v4-pro` and `deepseek-flash`; **no `deepseek-v4-flash`**. So the fast model is `deepseek-flash`.
  - Its own example uses `deepseek-flash[1m]` throughout. The template's notes say so.
  - All of this is recorded in AC §3.8, which this task adds.
- **The profile folder (the user's Q15)** is `make_folder(state_dir, profile_id, template)`.
  - It writes `<state>\profiles\<uuid>\<file>` with exactly the template's text, and nothing else.
  - Only a 36-character UUID names a folder.
  - The same text again changes nothing. A file the user edited is never overwritten: refused, left as it is.
  - Nothing is written anywhere else, and never into an agent's own folder.
- **Tests:**
  - every template's set and unset names are found, as `` `NAME``, in the text of its AC sections. This caught DeepSeek's `ANTHROPIC_API_KEY` removal, which wasn't documented, so AC §3.8 now says why;
  - DeepSeek is first and exactly as documented;
  - DeepSeek is the first template for each other CLI;
  - every template passes `environment::validate`;
  - a folder exactly when there is a config, and `waits` exactly when not Claude;
  - the wire's key, example and folder flags;
  - no config holds a key;
  - the folder: its own, exact, written once, never overwriting, bad ids refused.
- **Mutants, all killed:**
  - a `/v1` on DeepSeek's URL;
  - an undocumented name (`ANTHROPIC_SMALL_FAST_MODEL`);
  - an edited config overwritten;
  - any id naming a folder;
  - the key written into the Codex config;
  - an example sent as fixed;
  - OpenRouter without its token.
- **Hands-on:** `docs/hands-on/profiles.md`.

### Part C: Codex CLI, the second adapter

#### Task C0: The recording (H-P1, needs the user's OK)
**What:** the real Codex CLI, installed by the user, signed in by the user, in scratch folders with a scratch `CODEX_HOME` the user copies their sign-in into (or an API-key profile), through Kaava's own spawn path. About **10 short prompts**: start and sit; a short turn; a command that needs approval; a long turn hidden; `/new`; exit; `codex resume <id>`; two tabs in one folder. Record the title and OSC behaviour, the cursor mode during approvals, bracketed paste, the rollout records on Windows, resume by id.
**Output:** an appendix to AC ("Codex CLI on Windows, recorded"), cleaned fixtures under `tests/fixtures/codex/`, and the phase rule.
**Cost:** each prompt is on the user's Codex plan or API key. Claude's episodic-memory plugin is not woken (no Claude process runs). **1 h** (+ the user's OK; C1–C3 can start from AC's documented shapes).

#### Task C1: Codex's `resolve`, `home`, `phase`, and the fake Codex
**Files:** `agents/codex/mod.rs`, `agents/codex/adapter.rs`, `tests/helpers/fake_codex.rs`, `tests/fixtures/agent-phases/codex.json`.
**Tests:** the npm shim resolved to the exe; `KAAVA_CODEX_PATH`; the real home refused in a test; P7. **1 h.**

#### Task C2: Codex's linker and its matrix
**Files:** `agents/codex/link.rs` (pure matcher), `agents/codex/watch.rs` (the day folder's watch, only while pending).

| # | Case | Expected |
|---|---|---|
| K1 | one Codex tab, a new rollout with its `cwd` after its spawn | linked |
| K2 | a rollout from another terminal, same folder, before the tab's spawn | not linked to it |
| K3 | two Codex tabs in one folder spawned 3 s apart, two rollouts | neither linked (ambiguous) |
| K4 | the same, 30 s apart, each rollout after its own tab and before the next spawn | each linked |
| K5 | `/new` in a lone tab | relinked to the new rollout |
| K6 | `/new` with another Codex tab in the folder | unlinked, "not linked" |
| K7 | a rollout across midnight | found in the next day's folder |
| K8 | a Resume (`codex resume <id>`) | linked from the start to `<id>` |
| K9 | a torn first line | read again once |
| K10 | no rollout in 2 minutes, at the prompt | not linked |

**Gate:** P8, P3. **1.5 h.**

#### Task C3: Codex's records: Spy, radar, brief, checks
**Files:** `agents/codex/records.rs`; fixtures from C0 (or AC's documented shapes until then).
**Tests:** shell calls → `ToolUse { Shell }` and checks; `apply_patch` → one `FileEdit` per file; user messages → `Prompt` hashes; `token_count` → `Usage` and `RateLimit`; unknown record types ignored and counted. **2 h.**

#### Task C4: Codex resume, fork, worktree, and the composer's decision
**Files:** `agents/codex/resume.rs` (the only builder of `resume <id>`, and of `fork <id>` if C0 proves it; the live check over Kaava's own tabs), `agents/codex/worktree.rs` (the only `--worktree` builder for Codex, with the shared preflight), `compose.rs` caps from C0.
**Tests:**
- argv exactly `[codex, "resume", <id>]`, with no `--last`;
- the worktree argv exactly as C0 recorded;
- a live Kaava tab with the id refuses;
- P2's guard. **1.25 h.**

#### Task C5: Codex's usage source
**Files:** `usage/codex.rs` (a `UsageSource`: tokens and rate limits from the Spy's batches and from a scan of `<home>\sessions\` like the Claude reader's), `usage/model.rs` (windows per account key), the meter's "from Codex" label.
**Tests:** a rollout's rate limits reach the meter labelled; Claude's and Codex's windows never mix; U1–U12 unchanged for Claude. **1.5 h.**

#### Task C6: Codex in the desktop
**Files:** `state/agents.ts` (`CODEX`), the launchers, the rail's lead-only card, the review's wording.
**Tests:** P7; a Codex tab with no recorded rule is neutral. **0.75 h.**

**As built (C1–C6, lane AP-C), before the recording.** H-P1 has not happened. Everything below comes from Codex's **public source**: openai/codex `57b493a648aa44547f5debf6e3344fcd2b2af529`, read, never run. Each field's file and line is in `crates/kaava-supervisor/tests/fixtures/codex/README.md`, marked "verify with H-P1". The fixtures there are synthetic. The source corrects AC §2.1 in five places:
- the title's code default is `["activity", "thread-name", "project-name"]`;
- the shell tool is `exec_command` with a string `cmd`;
- `apply_patch` is a freeform `custom_tool_call`;
- rollouts are made only at the first prompt (`deferred_creation`), and recompressed to `.jsonl.zst` after 7 days;
- new threads may be "paginated", with prompts in `item_completed` `UserMessage` items, not `user_message`.

What was built, by task:
- **C1, `agents/codex/`:**
  - `CODEX` is in `ADAPTERS`. On the wire it is `program: shell` with `agent: "codex"` (AP14).
  - `resolve` takes `KAAVA_CODEX_PATH`, else a `codex.exe` on PATH. npm's `codex.cmd` resolves to **`node <dir>\node_modules\@openai\codex\bin\codex.js`**, not the package's inner `codex.exe`. This departs from §2.3: the JS launcher sets `CODEX_MANAGED_PACKAGE_ROOT` and `CODEX_MANAGED_BY_NPM`, which Codex reads for its install method, so skipping it would start a Codex unlike the one typed in Windows Terminal.
  - `home` is `KAAVA_CODEX_HOME`, else the tab's non-empty `CODEX_HOME`, else `%USERPROFILE%\.codex`, guarded in tests.
  - **The phase rule comes from the TUI's own title code.** Working: a spinner frame `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`, alone or then a space. Needs you: `[ ! ] Action Required` or its blink `[ . ]`. Idle: any other title. Unknown: no title. It is the same in `state/agents.ts` (`CODEX`), over the shared `agent-phases/codex.json` (15 cases).
  - `tests/helpers/fake_codex.rs` is the fake Codex.
- **C2, the linker:**
  - The pure matcher is `codex/link.rs`, with K1–K10 in `tests/codex_link.rs`.
  - The watch is `codex/watch.rs`: one names-only tree notification on `sessions\` (`DirWatch::start_tree_names`), so appends never wake it. It lists only day folders written since the earliest tab's spawn, and reads only new rollouts' first lines.
  - It departs from "only while pending": the watch lives while any Codex tab is followed, so `/new` relinks a lone tab (K5). Idle still reads and lists nothing (P3's test).
  - Rollouts that started before a tab's spawn, `exec` and subagent threads are never linked.
  - Not linked after 120 s at the prompt; a later rollout still links the tab. It is 120 s, not Claude's 10 s, because the rollout comes only with the first prompt.
- **C3, `codex/records.rs`:** produces `exec_command`, `local_shell` and legacy shell calls; one `FileEdit` per patch file, relative to `session_meta` / `turn_context` `cwd`; results by `call_id`; prompts in either history mode; `compacted`. Over `tests/fixtures/codex/*.rollout` (`tests/codex_records.rs`). **The Spy does not follow rollouts yet** (`caps.transcript` false): `SpyHub` is still Claude's, and its split is the next step.
- **C4, `codex/resume.rs`:**
  - It is the only builder of `resume <id>`, `fork <id>` and the bare `resume` (the picker).
  - Only an id that is a UUID is passed, never a "most recent" flag (`parity_agents.rs`: Codex's row, and words found as built strings).
  - Codex keeps no pid file. A live Kaava tab linked to the id is the writer (`ResumeCtx::held`); Fork skips that check.
  - **The worktree flag is not built** (`codex/worktree.rs`, `caps.isolate` false). AP12 waits for H-P1, and `parity_claude.rs`, kept unchanged, allows that literal only in Claude's module.
  - The composer stays off (`caps.composer` false).
- **C5, `usage/codex.rs`:** reads `token_count` (tokens; primary and secondary `used_percent`, `window_minutes` and `resets_at` in Unix seconds; `plan_type`) and the newest limits under a home, keyed `codex:<plan>`. **Not wired to the meter yet.**
- **C6:**
  - Wire, behind `FEATURE_AGENTS`: `agents` → `agents { list }`, with `installed` from a file check; `spawn_agent { agent, cwd, cols, rows, profile? }`; `SessionInfo.agent`.
  - A Codex tab's row stores `codex` as its program, so it comes back as Codex's ended tab, never continued as a shell.
  - Desktop: `CODEX`, `kindOf`, and `offered`, so the menu shows "New Codex session" only when the supervisor says it is installed. The ended-tab Resume and Brief buttons ask `capsOf` (`link`, `transcript`).
  - Main JS 180.31 / 190 KB.

Two existing assertions changed, both by design:
- Part A's `adapter("codex").is_none()` ("no second adapter in Part A");
- the exact feature lists, which gain `agents`.

**As built after the recording (H-P1, 2026-12-20, branch `codex-live`).** Codex CLI 0.179.0 was recorded in Kaava test windows, signed in from a scratch copy of the user's sign-in (`tests/codex_record.rs`, ignored; the redacted rollouts are `fixtures/codex/recorded-0.179-*.rollout`). What the recording changed:
- **Its own state report.** Codex 0.179 sends OSC 7501 `state=<idle|working|blocked|done>:app=codex[:kind=…][:id=…]`, and `state=clear` when it exits. The VT parser keeps it (`Signals.agent`, `AgentReport`, optional on the wire). The adapter's phase reads it before the title (blocked → Needs you), and the title stays the rule for an older Codex.
- **Codex typed in a shell.** A plain shell whose report says `app=codex` is followed as Codex (`agents::reported`). Its first report adopts it: its link goes Pending, and the linker tracks it from 20 s before (`CODEX_SHELL_SLACK`). Its `clear` releases it: `not_linked`, and the shell lives on (`tests/codex_shell_e2e.rs`).
- **The TUI's threads.** A 0.179 rollout's first line says `source: "vscode"` with `originator: "codex-tui"` and `thread_source: "user"`: interactive. The desktop app's (`codex_work_desktop`) and subagents' (`parent_thread_id`) are not.
- **Code mode.** Commands are a `custom_tool_call` named `exec` holding a script: read as `exec_command` with the script's first `cmd:` string. Its `wait` calls are skipped.
- **Limits.** One weekly window on the recorded plan (`prolite`), no 5-hour one. A Codex turn's end makes the usage thread read the newest limits; `UsageState.codex` carries them, never mixed with Claude's windows.
- **The agents card (C3, cut down).** `agents::codex::spy`: each linked Codex tab's rollout is read by the neutral tailer and Codex's records. One thread checks a rollout's size every second only while its tab works or waits for its user. It sends `lead.tool` (the call now) and `lead.tools` through the Spy's hub, only on a change. It reads no children, transcripts or edits.
- **`resume_in` names its agent** (`FEATURE_RESUME_IN_AGENT`, `agent: "codex"`). Reopen closed tab resumes a Codex conversation by Codex's own checks and `codex resume <id>`. An older supervisor ignores the field, so a client names another agent only where the feature is listed.

### Part D: Gates, docs, hands-on

#### Task D1: Gates, docs and the hands-on round
P1–P12, 4 rounds alternated; DESIGN §2 and §13 updated (other CLIs in scope through adapters; still no provider logos); `docs/ROADMAP.md`; "As built" notes.
**Hands-on (H-P2):** make an OpenRouter or Bedrock profile from its template, set its key, start a Claude tab with it, see the chip, resume it after a relaunch with the same profile; start a Codex tab: the rail's lead card, Peek, a resume by id; Clear the key and see the spawn refused by name. **1.5 h** (+ ~1 h wall clock of measuring).

---

## 7. Size, order and parallel work

| Task | What | Agent hours | Depends on | Lane |
|---|---|---|---|---|
| A0 | baseline | 0.5 | — | AP-A |
| A1 | trait, registry, `resolve`/`home`/`phase` | 1.5 | A0 | AP-A |
| A2 | neutral records, tailer split | 2 | A1 | AP-A |
| A3 | the `Linker`, the Spy's watch set | 1.5 | A2 | AP-A |
| A4 | resume, isolate, the parity guard | 1 | A1 | AP-A (after A1, beside A2) |
| A5 | caps on every surface, the shared fixture | 1.5 | A3, A4 | AP-A |
| B1 | profiles, the merge | 1.25 | — (only `environment.rs`, `programs.rs`) | AP-B, from the start |
| B2 | the key store, the redactor | 2 | B1 | AP-B |
| B3 | messages, `SpawnAgent`, Resume's profile | 1 | B2; A5 for `SpawnAgent`'s `agent` | AP-B |
| B4 | the UI | 2 | B3 (fixtures) | AP-B |
| B5 | templates | 0.5 | B1 | AP-B |
| C0 | the Codex recording | 1 | **H-P1** | any time |
| C1 | Codex resolve/home/phase, fake Codex | 1 | A1 (C0 for the phase rule) | AP-C |
| C2 | Codex linker, matrix | 1.5 | A3 | AP-C |
| C3 | Codex records | 2 | A2 | AP-C |
| C4 | Codex resume, fork, worktree, composer | 1.25 | A4, C2 | AP-C |
| C5 | Codex usage | 1.5 | C3 | AP-C |
| C6 | Codex in the desktop | 0.75 | A5, C1 | AP-C |
| D1 | gates, docs, hands-on | 1.5 (+ ~1 h wall clock) | all | last |
| | **Total** | **≈ 25** | | |

- **Three lanes:** **AP-A** (the seam: A0 → A1 → A2/A4 → A3 → A5), **AP-B** (profiles and keys: B1 → B2 → B3 → B4, B5 any time after B1; it touches only `environment.rs`, `programs.rs` and `state/` until B3), **AP-C** (Codex: starts once A1–A3 are merged; C0 whenever the user says go). With three agents, about 11 agent hours elapsed before D1.
- **Claude-only users get Part A and Part B and nothing else changes for them** (P1, P2). Part C can wait without blocking A or B.
- **Merge friction:** `session.rs` (`LinkHub`, the spawn path), `messages.rs` and fixtures, `programs.rs` (A1 and B1 both touch `spawn_spec`: A1 lands first, B1 rebases), `parity_claude.rs` → `parity_agents.rs` (A4 owns the rename).

**Human checkpoints:**
- **H-Q:** the questions below, before B4 and C1.
- **H-P1:** the Codex recording (C0): about 10 real Codex prompts on the user's plan or key, with the user's own install and sign-in.
- **H-P2:** the hands-on round (D1).
- Measuring windows: A0 and D1 need a quiet PC (about 1 h each), serialized with the other plans' measuring.

---

## 8. Risks

1. **The refactor changes Claude's behaviour by accident.** *Mitigation:* AP2; P10's byte-identical events over every fixture; every existing test unchanged; Part A merged alone.
2. **Codex's formats change** (the rollout records are not a documented API; the CLI moves fast). *Mitigation:* unknown records ignored and counted; fixtures pinned to a version; the version from `session_meta` shown in the tooltip; a parse-failure rate above 5 % turns the Spy for that tab to "unknown" rather than wrong.
3. **Linking Codex without a pid file is weaker.** *Mitigation:* the K-matrix's "ambiguous is not linked"; Choose conversation… as the fallback; the user can always resume through Codex's own picker.
4. **A key leaks through the agent.** The agent's shell commands inherit the environment, so `env` or a crash dump can put a key into its transcript or a log of its own. *Mitigation:* stated plainly in Customize and the docs; Kaava's own stores are redacted (AP11); keys are passed only to tabs that need them (P5). Not solvable without changing the agent.
5. **Same-user malware reads the key** (DPAPI's limit, P §4.1). *Mitigation:* none within Kaava; stated, as for the saved screens.
6. **A profile breaks a CLI** (a wrong base URL, a missing region). *Mitigation:* templates with the documented names; the diff preview; the CLI's own error is on screen; Kaava never probes.
7. **Subscription versus API billing surprises** (a profile with `ANTHROPIC_API_KEY` moves Claude off the subscription). *Mitigation:* §2.4's warning on that template and on any profile that sets the name.
8. **A CLI's own config beats the profile** (Claude's settings `env` block, Codex's `$CODEX_HOME\.env`, Gemini's saved auth type; AC §3.7). *Mitigation:* §2.4's read-only warnings; a prepared home folder per profile where needed.
9. **The registry grows a per-adapter cost.** *Mitigation:* adapters are statics; linkers and watches exist only while a tab of that adapter runs (P1, P3).
10. **Answering a terminal query changes how a CLI draws.** Claude stops its title spinner once `OSC 7501 ; ?` is answered (AC §3.1). *Mitigation:* `vt.rs` keeps answering only what xterm.js and WT answer; a test asserts OSC 7501 gets no reply.

## 9. Deferred

| What | Why | Where |
|---|---|---|
| More adapters, in this order: Gemini CLI (or Antigravity CLI), Qwen Code, Copilot CLI, OpenCode, Goose, Aider, Cursor CLI, Amp | one proven second adapter first; each needs its own recording. Cursor and Amp can't use other providers; Amp keeps no local transcript | after D1, one plan each (AC §1, §5) |
| Arguments in a profile (`--model`, `--profile`, `-c key=value`) | "environment only" keeps argv `[exe]`; flags are the user's to type | question 4 |
| Kaava-made worktrees for CLIs without a worktree flag | needs the mutating git wrapper (S3b, N3, N11, S11) | with the repo-safety mutating work |
| Provider balances and credits (OpenRouter's key endpoint, Bedrock cost explorer) | a network call with the key; AP13 | not planned |
| Installing or updating CLIs, local model servers | Kaava starts what the user installed | not planned |
| A gateway or proxy for keys (so the agent never holds them) | changes what the CLI talks to; parity and trust; Pro territory at most | the open-core question |
| Linking a CLI typed inside a shell tab | Phase 1 D15, for every adapter | not planned |
| Provider logos | DESIGN §2: role glyphs and identity colours | not planned |

---

## Questions for the user

1. **Claude moves behind an adapter seam first, with no change of behaviour** (AP1, AP2), merged on its own before any other CLI. *Recommended: yes.*
2. **The second adapter is Codex CLI** (AP3). Its reasons:
   - a spinner title by default;
   - appended JSONL sessions with their id and folder;
   - resume by id, and its own `--worktree`;
   - `CODEX_HOME` for tests;
   - plan rate-limit percentages for the forecaster;
   - native Windows.

   Gemini CLI (or Antigravity CLI, which replaced it for free and Google One users) comes third, then Qwen Code. *Recommended: Codex.* Gemini's title also names "action required", which is the richer signal. But its sessions are whole JSON files rewritten per update, and it gives no limit numbers (AC §5).
3. **Profiles are environment only** (AP5). They take no arguments and no working folder, and Kaava writes no config. A profile may set a config-folder variable (`CODEX_HOME`, `CLAUDE_CONFIG_DIR`) that points at a folder you prepared. *Recommended: yes.*
4. **Codex providers through a folder you prepare** (AP5). Codex can't be pointed at OpenRouter, Bedrock or Ollama by environment alone (AC §2.1). Its profile sets `CODEX_HOME` to your folder, and Kaava shows the `config.toml` to put there, with Copy. The alternative is allowing visible `-c key=value` arguments in a profile. *Recommended: the prepared folder;* arguments stay deferred, so argv stays `[exe]`. The cost is a separate Codex sign-in and history per folder.
5. **The default is "Your environment", adding nothing** (AP6), so a Claude-only user sees no change. *Recommended: yes.*
6. **Per tab, defaulted per project; Resume and Fork reuse the tab's profile** (AP7). *Recommended: yes.*
7. **The key store: DPAPI per secret, write-only from the UI, no "show", no export** (AP9, AP10). *Recommended: yes.* To change a key you set it again.
8. **Redact live keys from Kaava's saved screens, frames, briefs and logs** (AP11). *Recommended: yes.* The agent's own transcript is beyond Kaava's reach, and Customize says so.
9. **Profiles for shell tabs too** (an `AWS_PROFILE` for a shell). *Recommended: yes,* with secrets allowed after a one-time "this shell and everything it runs can read the key".
10. **No isolated sessions for CLIs without their own worktree flag** (AP12) until the mutating git work. Codex's `--worktree` is offered once the recording shows how it names its worktree. *Recommended: yes.*
11. **No provider network calls** (AP13): usage for API-key profiles is "est." from tokens and the pinned prices. *Recommended: yes.*
12. **The Codex recording H-P1:** about 10 real prompts, with your own Codex install and sign-in (or an API-key profile), in scratch folders. *Recommended: yes, when you want Part C;* Parts A and B don't need it.
13. **Read your Claude settings to warn when their `env` block would override a profile** (§2.4). Kaava reads only the variable names and writes nothing. *Recommended: yes.* Without the warning, a profile can silently do nothing.

**Decided 2026-11-27** (the user, answering the list). Every question takes its recommended answer, except:
- **Q2 (adapters, and DeepSeek):** the user likes DeepSeek. DeepSeek is a provider, not a CLI, so it becomes a **first-class launch-profile preset**, offered before any second adapter.
  - **Claude Code on DeepSeek**, through DeepSeek's Anthropic-compatible endpoint (`ANTHROPIC_BASE_URL=https://api.deepseek.com/anthropic`, the key as `ANTHROPIC_AUTH_TOKEN` from the key store, `ANTHROPIC_MODEL` = `deepseek-v4-pro` or `deepseek-v4-flash`, per DeepSeek's own docs, api-docs.deepseek.com/guides/agent_integrations/claude_code). Check the current endpoint and model names when this is built.
  - **Codex, Qwen Code and OpenCode on DeepSeek**, through its OpenAI-compatible endpoint.
  - Codex stays the second adapter.
- **Q4 (Codex providers):** "Kaava should assist more in this if desired."
  - On the user's click, Kaava may **create a profile folder of its own**, for example a `CODEX_HOME` under Kaava's state, and write that folder's config there. The user sees the exact text first. The rule becomes: Kaava never edits the agent's *existing* config (`~/.claude`, `~/.codex`, ...). A folder Kaava made for a profile, previewed and confirmed, is allowed.
  - Showing the text to copy stays available.

**Decided 2026-11-27 (the user): per-project model and effort; Kaava may change a project's `.claude/settings.local.json` only with approval of the exact diff; never global settings.** The user's words: "We should be able to adjust the model and effort settings within Kaava for specific projects when user approves." A deliberate, narrow exception to "Kaava never edits Claude's config" (the hard rules above).

- **What Claude Code's public docs say** (read 2026-11-27):
  - https://code.claude.com/docs/en/env-vars:
    - `ANTHROPIC_MODEL`: "Name of the model setting to use". `--model` and `/model` override it; it is read before the settings `model` key.
    - `CLAUDE_CODE_EFFORT_LEVEL`: `low`, `medium`, `high`, `xhigh` or `max` ("available levels depend on the model"). It "takes precedence over `--effort`, `/effort`, and the `modelSettings` and `effortLevel` settings"; a `maxEffortLevel` cap still applies; `auto` or `unset` sends no effort.
    - Thinking: `MAX_THINKING_TOKENS` (a fixed budget; `0` turns thinking off on the API, except on Opus 5.5, Sonnet 5.5, Haiku 5.5 and Fable), `CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING`, `CLAUDE_CODE_DISABLE_THINKING`. Not offered: on current models effort governs adaptive reasoning.
    - Also documented, not used here: `ANTHROPIC_DEFAULT_MODEL` (the model for new sessions when nothing else picks one), `ANTHROPIC_DEFAULT_{OPUS,SONNET,HAIKU,FABLE}_MODEL` (what an alias resolves to), `CLAUDE_CODE_SUBAGENT_MODEL`, `CLAUDE_CODE_SUBAGENT_EFFORT`.
  - https://code.claude.com/docs/en/model-config:
    - the aliases `default`, `best`, `fable`, `sonnet`, `opus`, `haiku`, `sonnet[1m]`, `opus[1m]` and `opusplan`, and the names `claude-opus-5-5`, `claude-sonnet-5`, `claude-haiku-5-5` and `claude-fable-5-2`;
    - the order: `/model`, `--model`, `ANTHROPIC_MODEL`, the settings `model`, `ANTHROPIC_DEFAULT_MODEL`;
    - effort resolves `CLAUDE_CODE_EFFORT_LEVEL` first, then a level picked in the session, `--effort`, the settings (`modelSettings`, `effortLevel`), and the model's default (Opus 5.5: `medium`). `effortLevel` takes `low` to `xhigh`: **"`max` isn't accepted"** in a settings file. A level a model doesn't support runs as the highest it does.
  - https://code.claude.com/docs/en/settings: `.claude/settings.local.json` is "you, in this one project only". Claude Code adds `**/.claude/settings.local.json` to the user's global git excludes the first time *it* writes the file; "if you create the file by hand, add it to `.gitignore` yourself". On Windows the file stays beside `.claude/settings.json`, in the folder Claude starts in. Its precedence is above the project's and the user's files, below `--settings` and managed settings.
- **What goes where:**
  - **The model: environment only.** A new Claude tab in the project gets `ANTHROPIC_MODEL`. `/model` still changes it in the tab.
  - **The effort, pinned: environment only.** `CLAUDE_CODE_EFFORT_LEVEL`, any of the five levels. The docs say it beats `/effort`, so the sheet says "`/effort` can't change it in the tab".
  - **The effort as a default `/effort` can still change: the approved write.** That is the one thing the environment can't carry. Kaava offers to write `effortLevel` (`low` to `xhigh`) into the project's `.claude/settings.local.json`.
- **The rule for the write:**
  - Only that file, only that key, only after the user approves the exact diff.
  - Never `~/.claude`, `CLAUDE_CONFIG_DIR` or `KAAVA_CLAUDE_CONFIG_DIR`, nor any folder inside one; never through a link or junction; never a file git tracks (a committed `settings.local.json`); never `.claude/settings.json`.
  - A malformed file (not JSON, not an object, not UTF-8, the key twice, over 256 KiB) is refused with a clear message ("… isn't valid JSON (line 3, column 1): Kaava leaves it as it is") and never overwritten.
  - `.gitignore` is never edited. When git doesn't ignore the file, the dialog says so.
  - Every write is recorded in `state.db` (`claude_setting_writes`: project, file, key, before, after, when) and listed in the sheet.
- **As built (lane `project-model`):**
  - **The shared merge** is `profiles::model_effort_vars` and `profiles::merge_model_effort`, with the names `MODEL_VAR` and `EFFORT_VAR`. They are the Studio lane's (`m2-ui`, merged at e703a54): this lane uses them and defines nothing of its own. The order on a new tab is the user's environment, then the profile, then the project's setting (`project_model::apply`), then a playbook step's override.
  - **Where it applies:** a new Claude tab (`spawn` with `program: claude`), a new isolated session (`spawn_isolated`), a start from the phone, and a playbook's new tabs. Resume, Fork and Isolate reuse the tab's own environment, as AP7 does for profiles. A shell gets nothing. A running tab keeps what it started with.
  - **The store:** migration `0014_project_models.sql` (step 13) makes `project_models(project, model, effort, updated_at)`, keyed by folder as `project_profiles` is, and `claude_setting_writes`.
  - **The wire**, behind `FEATURE_PROJECT_MODEL = "project_model"` (listed only with `state.db`; `kaava_ipc::project_model`, `fixtures/project_model_msgs.json`):
    - `project_models { project? }` is answered by `project_models { list, models, efforts, writes }`. Each entry also says which of the two names the project's default profile sets (`profile_sets`), which the user's Claude settings' `env` block sets (`settings_win`, names only), and the local `effortLevel`.
    - `project_model_set { project, model?, effort? }`.
    - `claude_setting_preview { project, key: "effortLevel", value? }` is answered by `claude_setting_preview { preview: { token, file, diff, git, creates, expires_at } }`.
    - `claude_setting_write { token }` is answered by `claude_setting_written { write }` then `project_models`.
    - Refusals are `project_model_refused { reason, message }`.
    - `key` is an enum of one value, so no other key can be asked for. The phone's bridge refuses all four messages.
  - **The approval path:**
    - `agents/claude/local_settings.rs`: `plan` reads and works out the exact new bytes and the diff. It keeps every other key and the file's own indentation, separator, line ending and byte order mark, and checks that the result parses to the old object with only that key changed. `write_approved` is the only writing function (S5s allows exactly it). It checks the path again, writes only if the file is byte for byte what the preview read, and replaces it with a temporary file and a rename.
    - `project_model.rs`: `preview` holds the plan under a new token, good for 5 minutes and at most 8 at once. `write` takes the token's plan, so a token works once. Git's word comes from `check-ignore` and `status` through `git.rs`, read only.
  - **The sheet** (`ui/ProjectModel.tsx`, a lazy chunk of 2.95 KB gzip with `projectModel.css?inline`) opens from the project's menu ("Model and effort…", per folder for a project of several) and from Customize.
    - It says "Applies to new Claude tabs in this project. Running tabs keep their model and effort."
    - Opus comes first in the model list. Nothing is set until the user picks: with no setting, a tab's environment hashes as before.
    - Effort is either "Fixed for new tabs" or "This project's Claude default", which asks first. `CLAUDE_CODE_EFFORT_LEVEL` is set only when the user picked an effort for the project, never as a default, and next to the picker the sheet then says "Fixed for new tabs; /effort in the tab won't override it".
    - **Why the approved write stays** (asked by the coordinator, since effort has a documented variable): the variable can carry an effort, but only a fixed one. An effort the user can still change with `/effort` in the tab can't be carried by the environment; only `effortLevel` in a settings file carries it. So the write is kept for that one choice, it is never the default, and nothing else uses it. If the user doesn't want that choice, dropping it removes `local_settings::write_approved` and its two messages, and nothing else changes.
    - The approval dialog shows the file's full path, the exact `-`/`+` lines, whether the file would be created, git's word, and "Never your global Claude settings". Only **Approve and write** sends the token.
  - **In the main bundle:** `modelLink`, the overlay row, the Customize row and the lazy loader: +0.15 KB gzip (181.13 to 181.28 KB at the lane's own commit; 183.01 of 190 KB with main and `m2-ui` merged).
  - **Tests:**
    - `project_model_e2e.rs` (the fake Claude, scratch folders, scratch git repositories and a scratch git config, so the user's global excludes never answer):
      - a new tab gets both variables; argv is `[claude]`; its names are the user's plus the two;
      - another folder, a shell, and a cleared setting get nothing; with no setting the hash is unchanged;
      - the profile's `ANTHROPIC_MODEL` is replaced;
      - the boundary values (64 characters, `max`) are kept; 65 characters, `opus --x`, `ultra` and a relative folder are refused.
    - The approval path, live:
      - a preview writes nothing;
      - a made-up token writes nothing, and a token works once;
      - the approved write is exactly the preview, it is recorded, and it keeps other keys;
      - git says "not ignored" for an untracked file and "ignored" for an ignored one;
      - a committed `settings.local.json` is refused and left unchanged;
      - a malformed file is refused with its line and column, and left unchanged;
      - the folder whose `.claude` is Claude's own is refused; Claude's folder gets no file, and its `settings.json` is unchanged.
    - Unit tests (`local_settings.rs`, `project_model.rs`, `state/project_models.rs`):
      - formatting is kept (indentation, separators, CRLF, a byte order mark, one-line files, strings holding braces);
      - each malformed form is refused;
      - the size limit holds at the limit and one byte past;
      - a file changed between the preview and the approval is refused, and theirs is kept;
      - no temporary file is left;
      - a junction to Claude's folder is refused, and so is a `.claude` that is a file (this test failed first, and `locate` now refuses it);
      - a token works once and expires; at most 8 previews are held;
      - git's word is right for each status form.
    - `parity_claude.rs`: `write_approved` is called only from `project_model::write`, and only after the token is checked, and that only from `claude_setting_write`; the file name is a constant; no code names `settings.local.json` or builds `--model`, `--effort`, `/model` or `/effort`.
    - `ProjectModel.test.tsx`:
      - the fixture is taken, and malformed messages are refused;
      - "applies to new tabs" is said, and the "fixed" note shows only for a pinned effort;
      - a pinned effort sends no preview;
      - a default effort sends the preview and nothing else until **Approve and write**, which sends its token;
      - **Don't change it** sends nothing, and an empty diff can't be approved.
  - **Mutants:**
    - **By hand, against the e2e, all caught:** `apply` a no-op; the spawn arm skipping the project setting; a shell getting it; the effort dropped; the profile winning over the project; the fixed-effort note shown for the default instead.
    - **`cargo mutants`** over the approval path's functions in `local_settings.rs` and `project_model.rs` (79 mutants; the lib's tests): 58 caught, 5 unviable, 16 missed. The tests were then strengthened:
      - the previews' bound and expiry;
      - a new file's `creates`;
      - git's renamed and unmerged entries;
      - an over-limit file that is valid JSON;
      - Claude's folders from both environments, through a stand-in for the supervisor's own;
      - `is_link` reduced to the reparse-point attribute, which every symlink and junction has.

      A second pass over the 28 mutants in those places: 23 caught, 1 unviable, 4 missed. One of the four, git's `2`-or-`u` entry, was missed because the test's file existed, so the file alone already said "tracked". With the file absent, the entry alone decides, and that mutant was then caught by hand. The other three are equivalent:
      - the expiry's `>` as `>=`, a one-millisecond edge;
      - the self-check's guard in `plan` (`!(none && none)` as `||`), reachable only if the text edit were wrong;
      - `read_now`'s `NotFound` guard as `true`, reachable only by a metadata error other than not found, which `locate` now prevents for a `.claude` file.

**Decided 2026-11-27 (the user): model and effort, easy to change.** The user's words: "it's when user approves but it should be easy to change." The approval stays exactly as it is; what changes is how near it is.

- **The chip.** Each project's model and effort as a small chip, "Opus · high", "Opus 5.5 · low", "Default · max" or "Default" (`profiles.ts` `chipLabel`): on the project's sidebar row (beside its button, never inside it) and on a Claude tab's strip (not a shell's). Existing button classes (`btn btn-ghost`) and three positioning lines in `shell.css`. A click opens the picker.
  - The effort shown is the fixed one, else the project's Claude default (`local_effort`).
  - **The words come before the picker's chunk:** main asks for `project_models` at each welcome with the feature, and a small reader in `profiles.ts` (`takeLabels`) takes that one message for the chips only. The chunk's own reader replaces it when it loads and keeps the chips up to date.
  - **In the main bundle:** the chip, its words and that reader, +0.45 KB gzip (183.10 to 183.55 KB of 190).
- **The picker** (`ui/ProjectModel.tsx`, still its own chunk, 3.31 KB gzip with its `?inline` CSS) is now compact. It is the same component from the chip, the project's menu and Customize.
  - Model and effort are applied as they are picked: there is no Save.
  - "Applies to new tabs in this project. Running tabs keep their model and effort."
  - Beside the effort, a three-way toggle:
    - **Fixed:** `CLAUDE_CODE_EFFORT_LEVEL`, environment only, no file and no approval. It says "Fixed for new tabs; /effort won't override it."
    - **Adjustable:** `effortLevel` in `.claude/settings.local.json`, through the approval. Nothing is sent until an effort is picked. Once the write is approved and done, the environment's fixed effort, which would win over it, is taken out.
    - **Unset:** neither. The environment's effort is removed, and the file is left as it is. If the file still sets `effortLevel`, the picker says so.
- **The approval, inside the picker.** The supervisor's exact `-`/`+` lines show right under the picker, with one **Approve** button (and Cancel). It is the existing path, unchanged: `claude_setting_preview`, then `claude_setting_write` with the single-use token, the 5-minute expiry, the byte-for-byte check and every refusal. Approve is the only thing that writes.
- **Undo last change** (a button under the picker while the project's last change can be undone).
  - **The wire:** `claude_setting_preview` takes an optional `undo` (a write's id). The preview says `undo` and `removes` (the file would be deleted), and a write's record says `undoable` and `undoes`. It is a new field on an existing message, not a new message: the bridge already refuses it, and the 112 variants stay as they are.
  - **What it does** (`local_settings::plan_undo`; `write_approved` writes it as any plan):
    - The file existed before the write: it goes back to exactly its bytes from before. This happens only if the file is still byte for byte what that write left; changed since, even by whitespace, it is refused and left as it is.
    - The write created the file: only that key is removed, and only while it still holds the value that write gave it. If the file then holds only `{}`, it is deleted (its `.claude` folder stays). The record decides whether Kaava created it, never the file's contents: a file that held `{}` before Kaava's write gets `{}` back and is kept.
    - It needs a preview and Approve, with its own token. Only the last write to a file can be undone, and an undo is not itself undone.
  - **The record** (migration `0016_setting_undo.sql`, step 15): `claude_setting_writes` gains `before_wrapped`, `after_wrapped`, `created` and `undoes`. The file's bytes before and after each write are kept, because rebuilding them from the key's value isn't exact (`{ }` would come back as `{}`).
    - The file is the user's own and its `env` block may hold a key, so each copy is wrapped by DPAPI on its own, as the key store's values are. The entropy names the row and the side (`kaava-setting-file-v1:<id>:before`). They are not under the day keys, which expire, and not through the sealer, whose redaction would change the bytes.
    - A newer write to the same file clears the older rows' copies.
    - A record from before step 15 keeps no copies, so it can't be undone, and the picker shows no Undo for it.
- **Tests** (each fails without its change: the mutants below; the UI's also failed against the old picker):
  - `local_settings.rs`:
    - the exact bytes come back (`{ }`, a byte order mark with CRLF, a tight separator);
    - a change since, even whitespace or a trailing newline, is refused, and so is a deletion or a change between the preview and the approval;
    - a created file: the key alone goes, and the file is deleted only when `{}` is left. Keys added since are kept, and a changed key is refused;
    - a file that held `{}` before is kept;
    - a record that claims an existing file but kept no bytes is refused.
  - `state/project_models.rs`: the copies are wrapped (a fake key in the file never appears), only the last write is undoable, a copy moved to another row does not open, an undo is not undone, a newer write clears the older copies, a pre-0016 record is not kept.
  - `project_model_e2e.rs` (live, the real supervisor, scratch folders): only the last change can be undone; the undo's preview writes nothing; a made-up token writes nothing; the bytes come back exactly; the token is spent; a file changed since is refused and unchanged; a created file is deleted only after Approve; another project's change is refused.
  - `ProjectModel.test.tsx` (against the old picker, 7 of its 11 tests failed):
    - the chip on the row and a Claude tab's strip, from main's reader, but not on a shell tab;
    - Fixed and the model are sent at once, with no file;
    - Unset is neither;
    - Adjustable sends the preview and nothing else until Approve, which sends its token, and then the environment's effort goes;
    - Cancel sends nothing, and an empty diff can't be approved;
    - Undo sends `undo` and only Approve writes;
    - the fixture's new messages are taken, and malformed ones are refused.
- **Mutants, by hand** (no `cargo mutants`).
  - **Rust, 11 of 12 caught:**
    - `write_approved` never deletes;
    - the exact-bytes undo skips its changed-since check;
    - every undo removes the key instead of restoring the bytes;
    - a created file is always deleted;
    - a created file's key goes unchecked;
    - older rows' copies are kept;
    - the copies are kept unwrapped;
    - a write is listed as undoable though it isn't the file's last;
    - `undo_of` ignores the last-change rule;
    - every write is recorded as creating its file;
    - an undo is recorded as an ordinary write.

    The "listed undoable though not the last" mutant was missed at first: clearing the older copies hid it. It was caught once the test added a newer row that clears nothing.

    The one left is equivalent: `undo_preview` without its project check. The file check after it refuses another project's change all the same.
  - **UI, 9 of 9 caught:**
  - Adjustable sends the environment instead of a preview;
  - Undo sends no id;
  - the chip prefers the file's effort to the fixed one;
  - main's chip reader takes nothing;
  - a chip on a shell tab;
  - Unset sends nothing;
  - a preview is written as it arrives;
  - the fixed note is shown for Adjustable;
  - the environment's fixed effort is kept after an approved Adjustable write.
﻿
**Decided 2026-11-28 (the user): per-individual-subagent models and effort, through approved subagent files.** A second narrow exception beside the settings key above, for Team Builder (docs/plans/2026-11-26-master-controller.md, Team Builder, "Decided 2026-11-28", which holds the design and what was built): Kaava may write Claude Code subagent definition files into a project's `.claude/agents/kaava/` folder, only after the user approved the exact file contents (every file's lines shown, one Approve that sends back exactly what was shown), kept out of git by that folder's own `.gitignore`, never over a file Kaava didn't write (its marker line and its recorded hash both decide), and undone exactly. No `--agents` flag: `claude` still starts exactly as typed. Optional and guided from the Team Builder; a team that doesn't opt in keeps the environment-only behaviour.
- **What it changes here:** a team with agent files never sets `CLAUDE_CODE_EFFORT_LEVEL` (it beats every subagent file's own `effort`): `profiles::TabModels::agent_files` makes the shared merge take it out, whatever set it (the user's environment, a profile, this project's fixed effort), and the lead's effort goes into this plan's one settings key, `effortLevel`, previewed with the files and written on the same Approve through `project_model::write` (the held token; `parity_claude.rs` lists the caller). `max` is no settings level, so then it stays the user's `/effort max`.
- **The write rule** (S5s, `scripts/repo-safety/rs_static.py`): `agents/claude/agent_files.rs::write_files_approved` joins `local_settings.rs::write_approved` and `worktree.rs::add_ignore` as the only writes in Kaava's Claude modules, each now named by its file's path; `agent_files.rs` and `state/agent_files.rs` are scanned and write nothing.
- **The record:** migration 0018 (each write's files, their bytes before and SHA-256 after); only a project's last write can be undone. Migration 0019 links each to the settings write its Approve made (`setting_write`).
- **One Undo for both (2026-11-28, the user asked for it):** the agent files' Undo also puts this plan's `effortLevel` back to its value before that same Approve (absent stays absent), in the same preview and Approve, all or nothing; the key holding another value now refuses the whole undo. The settings write that does it is recorded as the **undo** of the Approve's settings write, so this plan's Model and effort dialog then offers no Undo for the file (an undo is never undone) and can't flip it back; a later change there is undoable as usual. Undoing the effort from the dialog first leaves the agent files' Undo to the files. Stop using them offers only the effortLevel back. Details: the master controller plan, Team Builder, "Undo covers the lead's effort".
- **Verified with a real Claude run (2026-11-28,** Claude Code 2.1.330, `claude -p --model haiku --setting-sources project,local --no-session-persistence --strict-mcp-config`, a scratch repo with two Kaava-format files in `.claude/agents/kaava/` under that folder's own `.gitignore` of `*`): gitignored subagent files load (`kaava-heron, kaava-otter` listed from the repo root); a linked worktree at `.claude/worktrees/lead`, where `claude --worktree` puts them and where the gitignored folder is absent, lists the main checkout's files too; a real delegation from a Sonnet lead in that worktree to `kaava-heron` (`model: "haiku"`) ran on `claude-haiku-5-5` (`resolvedModel` in the Agent tool's result), the lead on `claude-sonnet-5-5`; quoted YAML scalars with escaped quotes parsed fine. **Not verified:** the file's `effort` being applied (not visible in the output), hot reload of a changed file mid-session, and worktrees outside the repo's folder (hands-on: `docs/hands-on/features-2026-11-28.md`, "Per-agent models").
