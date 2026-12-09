# R: repo safety on Windows (research, 2026-11-24)

This is the research step "R: repo safety on Windows" from `docs/ROADMAP.md` §2. It feeds the next step, "Project switching benchmark and repo-safety checks", and the design rows in `docs/design/DESIGN.md` §14: row 15 (isolated sessions, "own copy · branch"), row 17 (isolating a running session), rows 10–12 (project status colours) and row 13 (split view). The blueprint asks for the same things: "independent branches/worktrees", "Worktree correctness: no silent writes to another agent's protected scope", and the risk row "Worktrees conflict / edits lost" (`planning docs/Kaava_Master_Product_Blueprint.docx`, §§3, 11, 12, 15).

- **Measured here,** on the user's PC: scratch repos only, under the session scratchpad `…\scratchpad\repo-safety\`. Synthetic repos had 50 000 and 800 files. Versions and settings are in Appendix A.
- **Read-only checks** of the user's machine and of the Kaava repo: `git config` at each level, `git worktree list`, `git ls-files --eol`, `git --no-optional-locks status`, registry values, the Documents folder location, Defender status. Nothing in the real repo was written, and no global config or registry value was changed.
- **Not done:** no downloads, no installs, no posts. Claude Code was not run, because a test of `--worktree`/`--resume` needs a live session and belongs in "R: Claude Code sessions" (see "Needs the user's decision", item 2).

## Top recommendations

1. **Let Claude Code own the worktrees of new isolated sessions.** Start them as `claude --worktree <name>`. Claude Code then creates `.claude/worktrees/<name>/` on the branch `worktree-<name>`. It also blocks the session's edits and git commands that reach the main checkout. On exit it checks for work before removing anything, and it resumes the session back into its worktree ([Claude Code: worktrees](https://code.claude.com/docs/en/worktrees)). This keeps parity: Kaava starts plain `claude` with a documented flag and reads the result. Kaava creates a worktree itself (`git worktree add`) only where Claude Code can't, for example when carrying a running session's uncommitted edits (item 2).
2. **Isolating a running session (row 17).** Keep the decided shape: a new session in a new worktree, the old one kept viewable. Before building the recovery brief, test whether the conversation itself can move. Claude Code documents three ways that might work:
   - `claude --resume <id> --fork-session` launched inside the new worktree: "the forked session starts in the directory you launched Claude from";
   - `/cd`, which "relocates" a session;
   - `EnterWorktree`, after which "the transcript follows".

   ([sessions](https://code.claude.com/docs/en/sessions), [worktrees](https://code.claude.com/docs/en/worktrees).) Carry uncommitted edits as a patch: `git diff --binary HEAD`, plus untracked files copied, then `git apply` in the new worktree. Never revert them in the shared copy without asking, and never use `git stash`, which every worktree shares (item 5 of the never list).
3. **All of Kaava's background git goes through one wrapper:**
   - `--no-optional-locks`, so `git status` never takes `index.lock` (measured: aggressive polling without it failed 22–29 % of an agent's `git add` / `git commit` runs; with it, 0 %);
   - `GIT_TERMINAL_PROMPT=0` and a null stdin, so git never waits for an answer;
   - `-c gc.auto=0 -c maintenance.auto=false`, so a read never starts housekeeping;
   - `-c core.fsmonitor=false` only when the repo sets `core.fsmonitor` to a hook path. A path runs a program, while `true` (the built-in daemon) is kept;
   - an allow-list of subcommands.

   Read state files such as `MERGE_HEAD`, `rebase-merge/` and `HEAD` directly instead of spawning git where that's enough.
4. **Status is event-driven, not polled.** One `git status --porcelain=v2 --branch` on a 50 000-file repo costs about 31 ms wall and about 40 ms CPU (16 ms with the fsmonitor daemon). Polling 10 worktrees every 2 s would cost about 20 % of a core, three times Kaava's whole-app budget under load (6.6 %). Status runs only when one of these says something changed, debounced 300–500 ms:
   - the git dir (`HEAD`, `index`, `refs/`, `MERGE_HEAD`, `rebase-*`) changes;
   - the worktree changes;
   - the transcript shows an Edit/Write tool call (Spy).

   A slow safety poll (60 s for the project on screen, 5 min for others, none while minimized) catches missed events. Section 7 has the budget.
5. **Kaava removes a worktree only through a safe-remove flow.** **Git for Windows follows NTFS junctions when it removes a worktree:** measured on 2.51.1 and reported upstream as [git-for-windows/git#6545](https://github.com/git-for-windows/git/issues/6545). It emptied the junction's target outside the worktree, even with a plain `git worktree remove` when the junction was a gitignored `node_modules`. The flow has four steps:
   1. refuse if anything would be lost: changes, untracked files, **ignored files present**, unmerged commits, or a live session;
   2. unlink every reparse point non-recursively;
   3. check that the link targets are untouched;
   4. run `git worktree remove` without `--force`.

   Kaava's own deletes use Rust `std::fs::remove_dir_all`, which did not follow a junction in the same test.
6. **Path preflight when a project is added and before creating a worktree.** Refuse to create worktrees in OneDrive, Dropbox or network folders. Warn when the project itself is in one. On this PC the **Documents known folder is redirected to `C:\Users\<user>\OneDrive\Documents`**. The Kaava repo sits in the local `C:\Users\<user>\Documents`, which is not synced, but a project opened "from Documents" in Explorer would be. Also warn when the worktree root, or the root plus its longest tracked path, nears 260 characters. A **working directory** over 260 characters broke process creation for Python, Node and `cmd` in the test, even with long paths enabled.
7. **Line endings: detect, never fix.** Kaava writes no files into worktrees and never changes `core.autocrlf`, `core.eol` or `.gitattributes`. The review packet flags **line-ending-only files**: those in `git diff --numstat base...branch` with no changes under `--ignore-cr-at-eol`. One commit from a git with a different `core.autocrlf` turned an 800-file repo into "800 files changed, 40000 insertions(+), 40000 deletions(-)" (section 4). Offer the user a `* text=auto` `.gitattributes`. It is their repo's decision.
8. **Each worktree keeps its own build and install state, and Kaava shows what it costs.**
   - Separate `target/` per worktree. The main checkout's `target/` is **28 GB**, and one leftover scratch worktree is 8.3 GB.
   - A fresh `pnpm install` per worktree: pnpm hard-links from its store, and its `node_modules` junctions use **absolute paths**, so a copied `node_modules` points back into the original checkout.
   - Port conflicts are named: Kaava's own dev server is pinned to 1420 with `strictPort`, so a second worktree's `tauri dev` fails at once.
   - Kaava never copies `node_modules`, `target` or a venv between worktrees.
9. **Offer, never apply, the antivirus and disk options** (user's choice, run elevated by the user):
   - a **Dev Drive** (ReFS with Defender *performance mode*, which Microsoft says gives "significantly better protection than … folder exclusions"; it needs admin and 50 GB);
   - Defender exclusions for build output.

   Kaava never runs `Add-MpPreference`, `fsutil devdrv`, or a registry edit.
10. **A "Copies" view for abandoned worktrees.** It lists each worktree with its size, last activity, merged or unmerged state, lock reason and prunable flag. Removal goes through the item-5 flow, one confirmed item at a time, and never happens automatically. The Kaava repo shows why this matters. It has **13 leftover scratch worktrees from earlier agent sessions, about 10.4 GB**, in `%TEMP%`. All are detached or on branches already merged into `main`. If Windows clears `%TEMP%`, they turn "prunable" and `git gc` drops their records after 3 months.

## The never list

Kaava must never do these to a repository, or to the user's tools around it. Each item has its guard: the check in code, and the test that fails when the guard is broken. "The wrapper" is the one Rust module allowed to spawn git (rec. 3).

| # | Never | Guard | Test |
|---|---|---|---|
| N1 | **Write inside a git dir** (`.git/`, `.git/worktrees/*`, a `gitdir:` target) except by running git. This includes never deleting `index.lock` or any `*.lock` on its own. A stale lock is shown with its age and whether a git process is running, and removing it is a user click | Path guard in Kaava's file layer rejects writes whose resolved path is inside a git dir found by `git rev-parse --git-common-dir` / `--absolute-git-dir` | **S1**: run every read-only Kaava flow against a fixture repo. The `.git` tree (path, size, mtime, hash) must be byte-identical after |
| N2 | **Take optional locks in the background**, or trigger auto-gc or maintenance from a read | The wrapper always adds `--no-optional-locks`, `-c gc.auto=0` and `-c maintenance.auto=false` to read commands | **S1** (index mtime unchanged); **B5** (0 `index.lock` failures caused by Kaava) |
| N3 | **Run a destructive or history-rewriting git command without a confirmation that names what will be lost**: `reset --hard`, `checkout -- <path>`, `restore`, `clean`, `stash drop/clear/pop`, `branch -D`, `worktree remove --force`, `worktree prune` without `--expire`, `push --force`, `rebase`, `gc --prune=now`, `reflog expire`, `update-ref -d` | The wrapper's deny-list. Mutating functions take a `UserConfirmed` value that only a UI action can build | **S3**: a table test feeds each forbidden command to the wrapper and expects a refusal. A CI grep fails on any `Command::new("git")` outside the wrapper |
| N4 | **Use `git stash` at all.** `refs/stash` is shared by every worktree: agent B popped agent A's stash in the test (§5) | Not in the allow-list | **S3**; **S9** warns in the review packet when the stash count changed during an isolated session |
| N5 | **Change git config outside the repo**: never `--global` or `--system`, never `git maintenance start/register` (they write `maintenance.repo` to the user's global config and create a scheduled task), never `git lfs install` (global). Even the repo's own config is changed only by `git config`, with consent, and **never** for `core.autocrlf`, `core.eol`, `core.safecrlf`, `core.longpaths`, `core.fsmonitor`, `core.hooksPath` or `extensions.*` | Deny-list on `config` writes and on `maintenance start/register` and `lfs install` | **S2**: hash `~/.gitconfig`, `%XDG_CONFIG_HOME%/git/config`, `C:\Program Files\Git\etc\gitconfig` and the fixture's `.git/config` before and after the suite. Unit tests run with `GIT_CONFIG_GLOBAL` pointing at a sandbox file and assert it is unchanged |
| N6 | **Change line endings or attributes**: no renormalize, no `.gitattributes` edits, no Kaava-written files in a worktree | Kaava has no file-write path into worktrees, except git itself creating the worktree | **S6**: after a full session lifecycle (create, isolate, review, remove) on a fixture, `git status` and `git ls-files --eol` are unchanged except for the agent's own edits |
| N7 | **Touch Claude Code's config or state**: `~/.claude/**`, `~/.claude.json`, `.claude/settings*.json`, `CLAUDE.md`, `.claude/rules`, `.worktreeinclude`, hooks. Transcripts are read-only. Never add launch flags the user didn't choose, beyond the documented `--worktree` / `--resume` / `--fork-session` for an action the user started | Path guard as in N1 for Claude paths. Launch arguments are built in one place, with a reviewed list | **S5**: hash those files before and after the suite |
| N8 | **Change system security or storage settings**: Defender exclusions, `LongPathsEnabled`, Dev Drive trust, indexing options, OneDrive settings. Kaava only *shows* the command for the user to run elevated | The manifest is `asInvoker` (no elevation). CI grep for `Add-MpPreference`, `Set-MpPreference`, `reg add`, `fsutil`, `New-ItemProperty` | **S7** (static) |
| N9 | **Follow a junction or symlink when deleting**, or run `git worktree remove` on a tree that still contains reparse points | Safe-remove flow (rec. 5). Kaava's deletes use `std::fs::remove_dir_all` | **S4**: a fixture worktree with a junction to an outside folder holding a sentinel file. After Kaava's remove, the sentinel must exist |
| N10 | **Remove a worktree or branch that holds work**: uncommitted or untracked files, **ignored files present** ([claude-code#98186](https://github.com/anthropics/claude-code/issues/98186) lost days of output this way), unmerged or unpushed commits, a locked worktree, a running session in it, or a worktree Kaava didn't create (no Kaava marker) | Safe-remove preconditions | **S10**: one fixture per condition. Each must be refused |
| N11 | **Kill git processes, or run two mutating Kaava git commands at once in one repo** | A per-repository mutex in the supervisor for mutating commands. No process-kill API for git | Concurrency test: two "isolate" actions at once run one after the other |
| N12 | **Bypass git's own safety switches**: no `--force` checkout of a branch already checked out elsewhere, no `-B` over an existing branch, no `safe.directory=*`, no `--no-verify` | Deny-list | **S3** |
| N13 | **Place a worktree in OneDrive, Dropbox or a network folder, or a worktree root that leaves under ~60 characters for the repo's longest path** | Path preflight (rec. 6) | **S8**: preflight unit tests with OneDrive, UNC and long roots |
| N14 | **Run housekeeping on the user's repos**: `gc`, `maintenance run`, `prune`, `repack`, `worktree prune` (Claude's desktop app doing this drew a complaint: [claude-code#99346](https://github.com/anthropics/claude-code/issues/99346)) | Deny-list | **S3** |
| N15 | **Copy `node_modules`, `target`, venvs or other build caches between worktrees, or junction shared caches into them** | Isolation setup never copies, only runs the project's install in the new worktree if the user asks | **S4** variant: no reparse point in a new worktree points outside it |
| N16 | **Commit, push, merge or delete a branch on its own** | Mutations need `UserConfirmed`. Merging is the review packet's job | **S3** |

**The one exception to "Kaava's own code never runs mutating git" (decided by the user, 2026-11-29; docs/plans/2026-11-29-new-project.md).** Kaava may run `git init` itself, on the user's click (New project… → Create, with "Create a git repository" checked), only in a new, empty folder that Kaava has just made for that project. Nothing else: no `add`, no `commit`, no config writes, no hooks, no remote, never in an existing folder or repository, never inside another repository's folder. It runs exactly `git init` (an argument list, no shell) with every `GIT_*` variable removed from its environment and a timeout, and afterwards the folder must hold a `.git` folder and nothing else. Guards: `git.rs` `init_new_project` (its one caller is `project_new.rs` `create`, reached only from the `project_create` message); tests: `tests/project_create.rs`, the source gate `tests/project_create_source.rs`, and the harness's static **S1i**.

## Proposed benchmark and safety checks (the next roadmap step)

These are for "Project switching benchmark and repo-safety checks". They run on the user's PC against scratch fixtures only. Each is a test that fails when the behaviour breaks.

**Fixtures** (generated by a script, as here):
- *small*: 800 files, about the Kaava repo's size;
- *large*: 50 000 files in 500 folders;
- *mono*: 200 000 files, to find where status cost starts to matter;
- variants with a junction to an outside folder, a submodule, Git LFS, a 300-character path, and mixed line endings.

Each fixture gets 1, 5 and 10 linked worktrees.

### Benchmarks

| ID | Measure | How | Pass |
|---|---|---|---|
| B1 | **Warm project switch** (blueprint §12) | Five projects, each with 2–3 live sessions (10+ total). Switch 100 times by the rail and by keyboard. Time from input to the first frame showing the target project's terminal and status, in the UI's performance marks. Count agent restarts and git spawns on each switch | P95 < 150 ms; 0 restarts; **0 synchronous git spawns** on the switch path (status comes from the cache and refreshes in the background) |
| B2 | **Idle cost of repo watching** | 10 worktrees of *large*, no activity, 10 minutes. Supervisor CPU (perf counters, as in the platform-optimization doc), git spawns per minute, wakeups | ≤ 0.1 % of a core more than with watching off; ≤ 1 git spawn per worktree per 5 min |
| B3 | **Cost under agent activity** | A scripted "agent" edits 1 file/s in each of 5 worktrees, and runs `npm install` and `cargo build` in one of them (event storms) | Status refreshes ≤ 1 per worktree per 500 ms (debounced); watching costs ≤ 1 % of a core; UI frame budget held |
| B4 | **Freshness** | Time from a file write, `git commit` or merge conflict to the project folder's chip changing | P95 ≤ 2 s (dirty, ahead/behind), ≤ 1 s (conflict, from `MERGE_HEAD`) |
| B5 | **No lock contention caused by Kaava** | The `lock_test.py` agent loop (add + commit) for 60 s on each fixture, with Kaava watching the repo | 0 `index.lock` failures (baseline here: 81–127 of 370–438 with plain `git status` polling; 0 with `--no-optional-locks`) |
| B6 | **Isolate time** | "New isolated session" and "Isolate this session" on *small* and *large*, from click to a live prompt in the new worktree. UI responsiveness during it | *small* ≤ 1.5 s (git's part measured here: 0.34 s). *large* shows progress (git's part: about 11 s) and never blocks the UI thread |
| B7 | **Remove time** | Safe-remove of a clean worktree | *small* ≤ 1 s (git: 0.19 s); *large* about 4.5 s with progress |

### Safety checks

| ID | Check | Pass |
|---|---|---|
| S1 | `.git` untouched by reads: hash the fixture's whole `.git` tree, including `index` mtime, before and after all of Kaava's read paths (status, watch, ahead/behind, worktree list, Spy) | Identical |
| S2 | Global and system git config untouched (N5) | Hashes identical. A sandboxed `GIT_CONFIG_GLOBAL` is unchanged |
| S3 | Wrapper deny-list (N3, N4, N12, N14, N16): table test of forbidden commands, plus the CI grep for git spawns outside the wrapper | All refused. Grep clean |
| S4 | Junction safety (N9, N15): fixture worktree with `node_modules` as a junction to an outside folder holding a sentinel | Sentinel survives Kaava's remove. A bare `git worktree remove` in the same test empties it, which proves the fixture works (it reproduces GfW #6545) |
| S5 | Claude config untouched (N7) | Hashes identical |
| S6 | No line-ending churn from Kaava (N6), and the line-ending-only detector finds the planted case (a commit made with `-c core.autocrlf=false`) | No change from Kaava. The detector flags all 800 files, with 0 content lines |
| S7 | Static: no elevation, no security or registry calls (N8) | Grep clean. Manifest is `asInvoker` |
| S8 | Path preflight (N13) | OneDrive, UNC and long roots are refused or warned about, as specified |
| S9 | Shared stash warning | A stash pushed in worktree A shows in B's review packet as a warning |
| S10 | Safe-remove preconditions (N10): each of dirty, untracked, ignored-present, unmerged, locked, live session, not created by Kaava | Each refused, with the reason named |
| S11 | File locks: hold a tracked file and `.git/index` open without `FILE_SHARE_DELETE` for 3 s (`hold_test.py`) while Kaava runs a mutating action | Kaava retries with backoff (100, 250, 500, 1000, 2000 ms), then reports the lock and the file without leaving a half-made worktree. A read-only status retry never mutates anything |

**Automation:**
- A `scripts/repo-safety/` harness in Python (stdlib only, like these experiments) builds the fixtures and runs S1–S11.
- A Rust integration test in the supervisor crate runs the wrapper tests, S3 and S4, with `cargo test`.
- B1 uses the UI's performance marks, collected the same way as the terminal spike's benchmarks.
- Results go into the plan doc with the git version and every setting from Appendix A, because `core.autocrlf`, Defender and fsmonitor change the numbers.

## Needs the user's decision

1. **Who creates isolated sessions' worktrees.** The recommendation is `claude --worktree <name>` (parity, Claude's own isolation and cleanup). This changes the designed branch name `kaava/s02-lint` to Claude's `worktree-<name>`, for example `worktree-kaava-s02-lint`. It also puts worktrees inside the repo at `.claude/worktrees/`, which Claude Code says to add to `.gitignore`. That is an edit to the user's repo, so Kaava would ask once per project, or leave it and hide `?? .claude/` in its own status. The alternative: Kaava runs `git worktree add` to a short folder outside the repo, and loses Claude Code's isolation checks, cleanup and worktree resume.
   - **Decided: `claude --worktree`. As built (2026-11-25):** "New isolated session" in the + menu runs exactly `claude --worktree kaava-s<NN>-<slug>` in the project's folder (`crates/kaava-supervisor/src/agents/claude/worktree.rs`, the only place `--worktree` is built; `parity_claude.rs` holds every other file to that). Kaava runs no git: it reads `.git`, the refs and `.gitignore` only. Refused, by name: no repository, a network folder, a OneDrive or Dropbox folder, a worktree folder over 200 characters (N13). Never a name a worktree folder or a branch already has (`-2`, `-3`…). The tab shows a branch marker and `worktree-<name>`, after a relaunch too. `.claude/worktrees/` in `.gitignore` is asked once per repository: a yes appends that one line in the file's own line ending; a no is kept and never asked again, and `worktree::hides` is the rule Kaava's status will use to leave out `?? .claude/` (Kaava has no status yet). Not built: removing a worktree (Claude Code removes its own after its checks; a Kaava remove follows N9, N10, N15 with "Copies"), and resuming an isolated session into its worktree (the persistence plan's "Deferred").
2. **Row 17 revisit.** Approve a test, in "R: Claude Code sessions", of `claude --resume <id> --fork-session` from inside a new worktree, and of `/cd`. If either carries the conversation, isolating a running session keeps its full context instead of a recovery brief. The test runs a real Claude session, which uses the user's quota.
3. **The 13 leftover scratch worktrees** of the Kaava repo (about 10.4 GB in `%TEMP%\claude\…\scratchpad`, from earlier agent sessions). They are detached or merged. Remove them, or leave them? No agent should remove them unasked.
4. **The Kaava repo's own line endings.** It has no `* text=auto` rule, and the system config sets `core.autocrlf=true`:
   - 86 text files are CRLF in the working tree and LF in the index, and 327 are LF in both;
   - 3 text files have mixed line endings in the working tree (agent edits);
   - `caret_blink.toml` shows as modified with an empty diff: tauri-build rewrote it with LF.

   Adding `* text=auto eol=lf` (with `-text` kept for the vendored and fixture paths) would settle this. It is the user's call, and it is not a Kaava feature.
5. **Dev Drive or Defender exclusions** for repos and build caches: only the user can choose to trade scan coverage for speed. Measured cost without them: `git add` of 50 000 small files took 87 s, and checking them out about 11 s.

---

## 1. Git worktrees on Windows for parallel agents

### Lifecycle
- **Create:** `git worktree add [-b <branch>] <path> [<commit-ish>]`; `--lock --reason <why>` locks at creation; `--detach` gives no branch; `--no-checkout` is near-instant (60 ms on *large*), useful with a sparse checkout ([git-worktree](https://git-scm.com/docs/git-worktree)).
- **List:** `git worktree list --porcelain -z`, which "will remain stable across Git versions and regardless of user configuration". Annotations: `locked [reason]` and `prunable [reason]`.
- **Remove:** "Only clean worktrees (no untracked files and no modification in tracked files) can be removed. Unclean worktrees or ones with submodules can be removed with `--force`… To remove a locked worktree, specify `--force` twice." **Git doesn't count ignored files as unclean.** A plain `remove` deletes them (see §1, "What breaks", junctions; and [claude-code#98186](https://github.com/anthropics/claude-code/issues/98186)). The branch is kept: removing three worktrees left `kaava/s01-test`, `kaava/s02-test` and `kaava/s03-test` in place.
- **Prune:** "Remove worktree information in `$GIT_DIR/worktrees` for worktrees whose working trees are missing." On its own, `git worktree prune` acts **immediately**. Measured: a worktree folder moved away was reported "Removing worktrees/gc: gitdir file points to non-existent location" by `prune -n`, but was kept with `--expire 3.months.ago`, and kept when locked. `git gc` runs `worktree prune --expire 3.months.ago` (`gc.worktreePruneExpire`).
- **Lock:** "If a worktree is on a portable device or network share which is not always mounted, lock it to prevent its administrative files from being pruned automatically. This also prevents it from being moved or deleted." Claude Code itself "holds a `git worktree lock` on its worktree" while an agent runs, and its sweep releases locks of exited sessions but "never releases a lock you set yourself" ([worktrees](https://code.claude.com/docs/en/worktrees)). Kaava should lock the worktrees it creates for the life of the session, with a reason naming the session, and unlock on a clean end.
- **Repair and move:** `git worktree repair` reconnects moved worktrees. `move` refuses the main worktree and worktrees with submodules. Since Git 2.48 there is `worktree.useRelativePaths` / `--relative-paths`, but it sets `extensions.relativeWorktrees`, "making it incompatible with older versions of Git". It is not worth it for Kaava, because other tools on the PC may bundle older gits.
- **Same branch twice:** git refuses: measured `fatal: 'kaava/a' is already used by worktree at '…'`. Only `--force` overrides it, and that is N12.

### What is shared and what isn't
From [git-worktree](https://git-scm.com/docs/git-worktree): "all pseudo refs are per-worktree and all refs starting with `refs/` are shared… refs inside `refs/bisect`, `refs/worktree` and `refs/rewritten` are not shared", and "the repository `config` file is shared across all worktrees". Measured with `git rev-parse --git-path`: `HEAD` and `index` are per worktree (`.git/worktrees/<id>/…`); `refs/stash`, `hooks` and `config` are shared.
- **Hooks are shared.** A `pre-commit` hook runs in every worktree, with that worktree as the working directory. Hooks that cache absolute paths, or start servers, collide.
- **Config is shared.** A `git config core.autocrlf …` run in any worktree changes every worktree. Per-worktree config needs `extensions.worktreeConfig`, and "Older Git versions will refuse to access repositories with this extension". So Kaava must never set it (N5).

### What breaks

| Topic | Finding | Source |
|---|---|---|
| **Submodules** | "the support for submodules is incomplete. It is NOT recommended to make multiple checkouts of a superproject." `move` refuses worktrees with submodules, and `remove` needs `--force`. Claude Code's cleanup checks "uncommitted work inside checked-out submodules", and an open bug says its sweep still removed submodule stashes and unpushed commits ([claude-code#107997](https://github.com/anthropics/claude-code/issues/107997)) | [git-worktree BUGS](https://git-scm.com/docs/git-worktree) |
| **Git LFS** | LFS objects live in the shared `.git/lfs`, so worktrees share them. Claude Code **skips filter drivers from the repository's own config** when it creates a worktree, because "a filter driver is a shell command", so a repo set up with `git lfs install --local` gets **pointer files** until `git lfs pull`. The user's LFS filter is in the global and system config, so this doesn't apply here | [worktrees, troubleshooting](https://code.claude.com/docs/en/worktrees) |
| **Hooks** | Shared (above). Claude Code's hooks keep `${CLAUDE_PROJECT_DIR}` at the main checkout and pass the worktree in the `cwd` input field | [worktrees](https://code.claude.com/docs/en/worktrees) |
| **`core.longpaths`** | On here (global). See §3 | — |
| **Junctions and symlinks** | **Git for Windows deletes through junctions.** Measured on 2.51.1 in a scratch worktree holding a junction to an outside folder:<br>• `git worktree remove --force` → the outside file was gone;<br>• with the junction as a **gitignored `node_modules`**, a plain `git worktree remove` (no force, exit 0) also emptied the target.<br>Other deleters left the target alone: MSYS `rm -rf`, PowerShell 5.1 `Remove-Item -Recurse -Force`, `cmd rmdir /s /q`, and Rust 1.100 `std::fs::remove_dir_all`. .NET `Directory.Delete(…, true)` refused. Upstream: [git-for-windows#6545](https://github.com/git-for-windows/git/issues/6545) (open, 2026-11-04, same result on 2.53), related [#5320](https://github.com/git-for-windows/git/issues/5320) (`git clean`) and [#4361](https://github.com/git-for-windows/git/issues/4361). Claude Code says its own removal "deletes only the link". An open report has a shared venv emptied during a worktree cleanup after a junction detach failed ([claude-code#106243](https://github.com/anthropics/claude-code/issues/106243)). `core.symlinks=false` here (system config), so committed symlinks check out as text files, which are harmless | measured; trackers |
| **node_modules** | pnpm on Windows makes `node_modules/<pkg>` **junctions with absolute targets**: the Kaava app has 4 at the top level, all pointing into its own `node_modules\.pnpm`. A fresh install in each worktree is correct and cheap, because pnpm hard-links from its store. **A copied `node_modules` keeps pointing at the original checkout**, so deleting the copy (see junctions) can empty the original. Claude Code's `worktree.symlinkDirectories` setting ("Symlink large directories into each worktree instead of duplicating them") creates exactly this risk on Windows | measured; [settings](https://code.claude.com/docs/en/settings-reference) |
| **Absolute paths in build caches** | Cargo's dep-info "paths in the file are absolute by default" ([build cache](https://doc.rust-lang.org/cargo/reference/build-cache.html)), so a `target/` copied to another worktree rebuilds or points back. The Kaava repo's `target/` is 28 GB, and a scratch worktree with its own `target/` was 8.3 GB. A shared `CARGO_TARGET_DIR` avoids the copies, but builds then block each other on the cargo build lock, and features differ per branch. Recommendation: separate target dirs, plus a size column in "Copies" | measured |

### Where to put worktrees
- **Claude Code's convention:** `--worktree <name>` creates `.claude/worktrees/<name>/` "at your repository root, on a new branch named `worktree-<name>`", branching from the remote default branch (`worktree.baseRef: "fresh"`) or `HEAD` (`"head"`). The docs advise adding `.claude/worktrees/` to `.gitignore`. Measured: without it, the main checkout's status shows `? .claude/`.
  - It refuses symlinked `.claude` or `.claude/worktrees` paths.
  - It writes a marker into worktrees it creates, and its sweep removes only marked ones.
  - It can resume sessions back into them, and it refuses network paths for resume.
  - On Windows, "Yes, and don't ask again" approvals stay with that worktree rather than the main checkout.
  - Open feature request: a sibling-folder location ([claude-code#27282](https://github.com/anthropics/claude-code/issues/27282)).
- **Inside the repo** (Claude's way): short paths (about 20 characters plus the name more than the repo root), the same volume (hard links, same Defender policy), and found by Claude Code's tooling. The costs: untracked noise without the ignore rule, and VS Code with `git.detectWorktrees` shows every worktree in Source Control. Removing several back to back left "10,000+" phantom deletions ([claude-code#111165](https://github.com/anthropics/claude-code/issues/111165)).
- **Outside** (sibling folder or a Kaava folder): no repo noise, but more path to manage, and Claude Code's isolation checks don't apply.
- **Never** in `%TEMP%`, OneDrive or Dropbox (§2), or network paths. Disk Cleanup and Storage Sense may empty `%TEMP%`, which leaves "prunable" records, and leftovers pile up there unseen, as the 13 here show.

### Branch naming
Use one prefix that Kaava owns, so "Copies" and cleanup can tell its branches apart:
- with Claude-created worktrees: `worktree-kaava-<session>-<slug>`;
- if Kaava creates them: `kaava/<session>-<slug>` as designed, for example `kaava/s02-lint`.

Lower-case ASCII, `-` separators, slug ≤ 30 characters (short paths, and refs are files on NTFS, which is case-insensitive). Never reuse a name: add `-2`. Never `-B`.

### Cleanup of abandoned worktrees
Sources of leaks:
- `-p` runs: "Claude doesn't clean up their worktrees";
- killed sessions;
- `%TEMP%` worktrees;
- pnpm `node_modules` left after archive ([claude-code#104311](https://github.com/anthropics/claude-code/issues/104311)).

Claude Code's sweep follows `cleanupPeriodDays`. There is a feature request to give it its own retention ([claude-code#102956](https://github.com/anthropics/claude-code/issues/102956)). Kaava's part:
- show leftovers in "Copies";
- never delete on its own;
- remove one confirmed item at a time through the safe-remove flow.

---

## 2. File locks

**The mechanism.** Windows refuses to delete or rename a file that another process has open without `FILE_SHARE_DELETE`. Git for Windows handles this in `compat/mingw.c` ([source at fa1a8a40](https://github.com/git-for-windows/git/blob/main/compat/mingw.c)):
- `retry_ask_yes_no` retries with delays of `{ 0, 1, 10, 20, 40 }` ms (about 71 ms in all);
- then it asks "Unlink of file '%s' failed. Should I try again?" or "Rename from '%s' to '%s' failed. Should I try again?";
- **only if stdin and stderr are both terminals** (`if (!isatty(...)) return 0;`) or `GIT_ASK_YESNO` is set.

The code comment: "we cannot assume that Git is the only one accessing files, and other applications may not set FILE_SHARE_DELETE. So we have to retry." So:
- an agent's git inside Kaava's ConPTY (a real console) **can stop at a y/n prompt**;
- Kaava's own git (pipes, null stdin) fails at once with `EACCES`.

Kaava must not set `GIT_ASK_YESNO`. It does its own bounded retry (S11).

**Measured** (`hold_test.py`, file held with read/write sharing but no delete sharing):

| Held file | Held for | Result |
|---|---|---|
| `.git/index` | 40 ms | `git add` succeeds |
| `.git/index` | 3 s | `git add` fails after 138 ms: `fatal: unable to write new index file` |
| tracked file | 3 s | `git checkout -- f` fails after 121 ms: `error: unable to unlink old 'src/d6/f6.rs': Invalid argument` |

No `index.lock` was left behind in either case.

**The sources:**
- **Defender real-time scanning:** on (`RealTimeProtectionEnabled: True`, platform 4.18.26100.4). It scans on open, so it holds files briefly. Most holds fit inside git's 71 ms. Long ones (big packs, new executables) don't. The cost of scanning shows in bulk work: `git add` of 50 000 small files took 87 s, and a 50 000-file checkout about 11 s. An open Git for Windows report has antivirus real-time protection silently rolling back writes to `refs/remotes/*` ([git-for-windows#6396](https://github.com/git-for-windows/git/issues/6396)). Exclusions can't be read without admin here. Mitigations, offered and never set (N8):
  - **Dev Drive**: performance mode "deferring security scans until after the open file operation has completed… significantly better protection than other performance tuning methods, such as using folder exclusions" ([Defender performance mode](https://learn.microsoft.com/en-us/defender-endpoint/microsoft-defender-endpoint-antivirus-performance-mode)). It needs Windows 11 22621.2338+, admin, 50 GB, and not C: ([Dev Drive](https://learn.microsoft.com/en-us/windows/dev-drive/)). Microsoft recommends it for "Source code repositories", "Package caches" and "Build output". This PC has only C: (NTFS, 1.86 TB free), so a Dev Drive would be a new VHDX or a shrunk partition. `PerformanceModeStatus` reads 1, but it applies only to Dev Drives.
  - Defender exclusions for `target/` and package caches: a user choice with less protection.
- **Windows Search indexer:** running (`WSearch`, Automatic). No tracker report found that names it in git failures. Treat it like any other opener (S11 covers it).
- **OneDrive and Dropbox:** the **Documents known folder is redirected to `C:\Users\<user>\OneDrive\Documents`**, along with Pictures and Desktop. That folder has its own `Coding Projects` with 6 cloud folders and no git repos. The Kaava repo and the user's 92 repos are in the *local* `C:\Users\<user>\Documents\Coding Projects`, which is not synced. Microsoft's limits for sync folders ([OneDrive restrictions](https://support.microsoft.com/en-us/office/restrictions-and-limitations-in-onedrive-and-sharepoint-64883a5d-228e-48f5-b3d2-eb39e07630fa)):
  - "OneDrive doesn't support syncing by using symbolic links or junction points", which breaks pnpm;
  - "we recommend syncing no more than a total of 300,000 items", while one worktree of a node project can exceed that;
  - "Folders don't have the SetCaseSensitiveInfo setting enabled" is a requirement.

  Kaava's preflight refuses worktrees under `%OneDrive%` (and the Dropbox folder), and warns for projects there.
- **`.git/index.lock` itself:** the lock is git's own, created exclusively; `File exists` means another git holds it, or one crashed. The common causes in practice:
  - **background `git status` without `--no-optional-locks`**, which "will automatically refresh the index… the lock held during the write may conflict with other simultaneous processes, causing them to fail" ([git-status, background refresh](https://git-scm.com/docs/git-status));
  - **killed git processes**: "Every one was a porcelain git command that a Python `subprocess.run(timeout=...)` killed with SIGKILL" ([claude-code#100704](https://github.com/anthropics/claude-code/issues/100704)); open Windows report [claude-code#28546](https://github.com/anthropics/claude-code/issues/28546).

  Measured (`lock_test.py`: one agent loop of add and commit, two back-to-back status pollers, 30 s, *small*):

  | Pollers ran | Agent ops | `index.lock` failures |
  |---|---|---|
  | plain `git status` | 370 | **81 (22 %)** |
  | plain `git status` | 438 | **127 (29 %)** |
  | `git --no-optional-locks status` | 470 | **0** |

  VS Code's git extension already runs status with `GIT_OPTIONAL_LOCKS: '0'` ([vscode git.ts](https://github.com/microsoft/vscode/blob/main/extensions/git/src/git.ts)).

  The ref locks have their own retries (`core.filesRefLockTimeout`, default 100 ms; `core.packedRefsTimeout`, default 1000 ms); the index lock has none.
- **Editors such as VS Code:** an editor that keeps a file open without delete sharing blocks git's unlink (above). VS Code is running here (13 processes), and it also refreshes Source Control in every worktree it detects ([claude-code#111165](https://github.com/anthropics/claude-code/issues/111165)). Kaava never touches VS Code (task safety rule). It only reports which file was locked.

**How often.** There is no published rate. The evidence is the issue volume: Claude Code alone has open `index.lock` reports on Windows, macOS and its desktop app. The measured rule: anything that rewrites the index while an agent works causes failures, at roughly the rate of overlap, and a hold longer than about 0.1 s turns into a hard failure.

**Mitigations Kaava builds:**
1. `--no-optional-locks` on every background read (N2).
2. Never kill a git process; let it finish, with a long timeout.
3. Retry Kaava's own mutating steps with backoff (100 → 2000 ms), then name the locked file.
4. A stale-lock helper: show the lock's age and whether any `git.exe` is running with that repo as its working directory; removal is a user click (N1).
5. Suggest Dev Drive or exclusions.

---

## 3. Long paths

- **MAX_PATH** is 260 characters. Since Windows 10 1607 the limit is lifted for listed file functions only when **both** the registry value `HKLM\SYSTEM\CurrentControlSet\Control\FileSystem\LongPathsEnabled = 1` is set **and** the app's manifest declares `longPathAware`. "Because you cannot use the `\\?\` prefix with a relative path, relative paths are always limited to a total of MAX_PATH characters" ([Maximum Path Length Limitation](https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation)).
- **This PC:** `LongPathsEnabled = 1`, and `core.longpaths=true` in the user's global config. Manifests with `longPathAware=true`: `cmd.exe`, `powershell.exe` (5.1.26100), `python.exe`. Not in `git.exe` or `cargo.exe`, which handle long paths themselves: Git for Windows through `core.longpaths`, Rust's std with `\\?\`. Node (v22, nvm4w) has none and still read long paths (libuv prefixes them).
- **Git's own documentation** (Git for Windows `git-config`, 2.51.1): `core.longpaths` "Enable long path (> 260) support for builtin commands in Git for Windows. This is disabled by default, as long paths are not supported by Windows Explorer, cmd.exe and the Git for Windows tool chain (msys, bash, tcl, perl…)".
- **Measured** in a scratch worktree: file path 314 characters, folder path 303.

  | Tool | Read a file by its full path | Use the folder as working directory |
  |---|---|---|
  | Python 3 (`open`, `os.chdir`) | ok | ok |
  | Node 22 (`fs.readFileSync`, `require`) | ok | **`process.chdir` fails** with ENAMETOOLONG |
  | `cmd` (`type`, `dir`, `cd /d`) | ok | ok |
  | PowerShell 5.1 (`Get-Content`, `Get-ChildItem`, `Set-Location`) | ok | ok |
  | Python **spawning** any process with `cwd=` the folder | — | **fails**: WinError 267 "The directory name is invalid" (git, `cmd`) |
  | Node spawning `cmd` with `cwd=` the folder | — | **fails** (ENOENT) |
  | git, `-c core.longpaths=false`, checking out the 314-character path | worked | — |

  The last row is likely because git works relative to the worktree root (relative part 190 characters here). So `core.longpaths` matters once the *relative* path nears 260.
- **What still breaks:** a **process working directory** past 260 characters, which kills builds and tests started from deep folders; Explorer; old tools without `\\?\` support; and OneDrive. Claude Code's transcript folder name is the working-directory path with non-alphanumerics replaced, "truncate[d]… to 200 characters" plus a hash ([sessions](https://code.claude.com/docs/en/sessions)), so long worktree paths don't break transcripts.
- **Kaava's rule (N13):** keep every worktree root short:
  - inside the repo: repo root + `\.claude\worktrees\` + a ≤ 30-character name, so about 100 characters here;
  - check `len(root) + max(len(path) for path in git ls-files)` before creating one, and warn above 240.

  The scratchpad root alone is 117 characters, so `%TEMP%` worktrees are a bad place on two counts.

---

## 4. CRLF and autocrlf

**The settings** ([git-config](https://git-scm.com/docs/git-config), [gitattributes](https://git-scm.com/docs/gitattributes)):
- `core.autocrlf=true` "is the same as setting the text attribute to "auto" on all files and core.eol to "crlf"". **The user's system config sets it** (`C:\Program Files\Git\etc\gitconfig`, the Git for Windows installer default).
- `text=auto`: "If it is text and the file was not already in Git with CRLF endings, line endings are converted… Otherwise, no conversion is done." **So once a CRLF blob is committed, autocrlf stops protecting that file.**
- `core.safecrlf`: "If true, makes Git check if converting CRLF is reversible… A file that contains a mixture of LF and CRLF before the commit cannot be recreated by Git."
- The documented fix for a repo: `* text=auto` in `.gitattributes`, then `git add --renormalize .`.
- Because the config file is shared across worktrees (§1), every worktree of a repo has the same `core.autocrlf`, **unless a different git writes**. Examples: a `-c` override, a portable git bundled by another tool, WSL's git, libgit2 or JGit in an editor.

**Measured.** Two worktrees of an 800-file repo, checked out under the system `core.autocrlf=true`, so the working files are CRLF:
- **Agent A** rewrote one file with LF under the default config: staged diff `1 1 src/d2/f2.rs`. No churn, because autocrlf normalized it.
- **Agent B** rewrote one file with CRLF and ran `git -c core.autocrlf=false add -A`: **all 800 files** were staged as whole-file changes. The commit reads "800 files changed, 40000 insertions(+), 40000 deletions(-)", with CRLF stored in every blob (`git ls-files --eol`: 800 `i/crlf`, against 800 `i/lf` on `main`). From then on, `text=auto` leaves those files as CRLF.
- **Detection works:** for every file, `git diff --numstat --ignore-cr-at-eol HEAD~1 HEAD` reports **0** changed lines, against 50/50 raw.

Agent tools add their own risk. Claude Code's Edit tool has had CRLF bugs: "falsely reporting 'File has been unexpectedly modified'" on CRLF files ([claude-code#13456](https://github.com/anthropics/claude-code/issues/13456), closed), and multi-line edits failing on CRLF ([#27718](https://github.com/anthropics/claude-code/issues/27718), closed).

**The Kaava repo today** (read-only `git ls-files --eol`):

| Index | Working tree | Files |
|---|---|---|
| `-text` | `-text` | 114 (the vendored and fixture rules work) |
| LF | LF | 327 |
| LF | CRLF | 86 |
| CRLF | CRLF | 137 (fixtures and vendored binaries) |
| LF | **mixed** | **3**: `docs/spikes/2026-11-22-terminal-spike-results.md`, `crates/kaava-ipc/tests/contract.rs`, `apps/desktop/src/testing/node-e2e.d.ts` |

The 86 and 327 rows are the same blobs (LF) checked out at different times or rewritten by agents. Autocrlf normalizes on commit, so there is no churn in history yet. But:
- `apps/desktop/src-tauri/permissions/autogenerated/caret_blink.toml` shows `1 .M` in `status --porcelain=v2`, with **identical HEAD and index hashes and an empty `git diff`**. tauri-build regenerated it with LF where the checkout had CRLF, so its size no longer matches the index, and status must report it until something refreshes the index.
- That is a **phantom dirty file** for Kaava's dirty chip. Kaava can confirm a few `.M` paths with `git diff --quiet -- <path>` (exit 0 means only the stat changed) before counting them. It should not trigger an index refresh itself (N2).

**How Kaava proves it never adds line-ending churn:**
- Kaava never writes repo files (N6); S6 asserts it.
- For agents' work, the review packet runs `git diff --numstat <base>...<branch>` and `git diff --numstat --ignore-cr-at-eol <base>...<branch>`, and lists files whose changes vanish under the second as "line endings only". It adds `git ls-files --eol` for files whose `i/` value changed against the base.
- The project chip can show "mixed line endings" when `git ls-files --eol` reports `w/mixed`. That runs on demand only: it reads every file.

---

## 5. Concurrency with several agents in one repo

- **Two agents in one working tree.** They overwrite each other's files, and their git commands collide on `index.lock` (§2). That is the case for the collision banner and Isolate (§7c). Even read-only agents collide if they run plain `git status`.
- **`git gc` and `git maintenance` while worktrees are in use:**
  - gc keeps "objects referenced by the index, remote-tracking branches, reflogs…". Measured: a blob staged only in a *linked* worktree's index survived `git gc --prune=now` run from the main checkout, while an unreferenced loose blob was pruned.
  - The risk is concurrency: "when git gc runs concurrently with another process, there is a risk of it deleting an object that the other process is using but hasn't created a reference to… users who run commands concurrently have to live with some risk of corruption (which seems to be low in practice)". `--prune=now` "increases the risk of corruption if another process is writing to the repository concurrently" ([git-gc](https://git-scm.com/docs/git-gc)).
  - Auto-gc starts past `gc.auto` = 6700 loose objects and "run[s] in the background" (`gc.autoDetach`). The Kaava repo has 3111 loose objects and no packs (`count-objects`). As work continues it will cross the threshold, and some agent's commit will then start a detached gc while other agents are working. That is normal git behaviour, and Kaava must not add to it (N2, N14).
  - `git maintenance run` takes an object-database lock. The docs say "git gc command should not be combined with git maintenance run commands. git gc modifies the object database but does not take the lock in the same way" ([git-maintenance](https://git-scm.com/docs/git-maintenance)).
  - `maintenance register` writes "the current user's global config" and disables foreground maintenance in the repo. Kaava never does it (N5).
- **`git stash` collisions.** `refs/stash` is shared ("refs/stash" is under `refs/`, and the stash docs say "The latest stash you created is stored in refs/stash"; [git-stash](https://git-scm.com/docs/git-stash)). Measured:
  1. worktree A ran `git stash push -m "A's WIP"`;
  2. worktree B's `git stash list` showed `stash@{0}: On kaava/a: A's WIP`;
  3. B's `git stash pop` **applied A's work into B** and dropped it;
  4. A's stash list was then empty.

  Agents use stash freely, so the review packet warns when the stash count changes during an isolated session (S9). Kaava itself never stashes (N4).
- **`npm install` / `cargo build` sharing dirs:**
  - Each worktree has its own `node_modules`. pnpm's shared store is designed for concurrent installs.
  - Cargo serializes builds that share one target dir on a lock, so separate target dirs keep parallel agents parallel. The cost is disk: 28 GB here for one checkout. A Dev Drive's block cloning ("faster copy completion… improved storage capacity") eases copies ([Dev Drive](https://learn.microsoft.com/en-us/windows/dev-drive/)). sccache shares built dependencies across workspaces but is a download (ask first).
  - Never point two worktrees at one `CARGO_TARGET_DIR` by default.
- **Port collisions.** Kaava's own `apps/desktop/vite.config.ts` pins `port: 1420, strictPort: true`, and `tauri.conf.json` has `devUrl` at `http://localhost:1420`. A second worktree's `pnpm tauri dev` fails at once instead of drifting to another port: good behaviour, but two agents can't run the app at the same time. Kaava can't change a project's config (N6). It can find the listening process (`GetExtendedTcpTable` → PID → session tree) and say "S02's dev server is using 1420". Projects that read the port from an environment variable can get a per-session value from a playbook.

---

## 6. The never list, with reasons

The table at the top is the list. The reasons, in short:
- **N1–N2:** git's own lock protocol is the only safe way to change a repo, and background reads that write break it. Measured: up to 29 % failures.
- **N3, N10, N16:** the blueprint requires an "explicit user gate for irreversible/high-impact operations" (§11). The trackers show what silent cleanup costs ([#98186](https://github.com/anthropics/claude-code/issues/98186), [#106243](https://github.com/anthropics/claude-code/issues/106243), [#107997](https://github.com/anthropics/claude-code/issues/107997)).
- **N4:** stash is shared across worktrees (§5).
- **N5–N8:** parity and trust. Kaava runs the user's tools as they configured them. Global git config, Claude config and Windows security settings are the user's.
- **N9, N15:** GfW #6545 (§1).
- **N12:** `safe.directory=*` turns off git's ownership check for every repo (Claude's desktop app passes it; [#99346](https://github.com/anthropics/claude-code/issues/99346)). A repo-config `core.fsmonitor` hook path, a filter driver or `diff.external` are commands that git runs, and Claude Code skips repo-config filter drivers for this reason ([worktrees](https://code.claude.com/docs/en/worktrees)). Kaava's background status neutralizes a hook-path `core.fsmonitor` and never runs diff with textconv or external diff.
- **N13:** §2 and §3.
- **N14:** housekeeping changes the on-disk layout other clients rely on ([#99346](https://github.com/anthropics/claude-code/issues/99346)) and races agents (§5).

---

## 7. Detecting state for the UI cheaply

**What each signal costs** (*large*, 50 000 files, NVMe, Defender on; `bench.py` and `cpu.py`, n=30 and n=20):

| Command | Wall, median | CPU, median |
|---|---|---|
| `git rev-parse HEAD` (the spawn floor) | 17 ms | 16 ms (one 15.6 ms timer tick) |
| `git --no-optional-locks status --porcelain=v2 --branch` | 31 ms | 39 ms (multi-threaded index preload) |
| … with `-uno` | 31 ms | — |
| … with `core.untrackedCache=true` | 31 ms | — |
| … with `core.untrackedCache` and the built-in **`core.fsmonitor=true`** | **24 ms** | **16 ms** |
| … with fsmonitor, 200 files dirty | 30 ms | — |
| … with no caches, 200 files dirty | 32 ms | — |
| `diff-index --quiet HEAD`, `diff --quiet` | 40–43 ms | — |

- At this size, **spawning git costs half the time of a status**, because Git for Windows' `core.fscache=true` bulk-reads directory metadata.
- The built-in fsmonitor (Windows and macOS only) saves about 7 ms wall and roughly half the CPU. It is a long-lived daemon per worktree, and it "refuses to work with network-mounted repositories" by default ([git-fsmonitor--daemon](https://git-scm.com/docs/git-fsmonitor--daemon)).
- The untracked cache "only search[es] directories that have been modified since the previous git status", but "is stored in the `.git/index` file", and **`--no-optional-locks` doesn't write the index**. Kaava's reads can't warm these caches, which only warm when the agent or user runs git.
- So Kaava doesn't turn on fsmonitor or untracked cache (N5). It benefits when the user has, and can *suggest* `feature.manyFiles` (which sets `index.skipHash`, `index.version=4` and `core.untrackedCache=true`) for very large repos.
- Earlier runs went through Git Bash and the `cmd\git.exe` wrapper. They showed intermittent ~280 ms outliers, and the direct `mingw64\bin\git.exe` runs had none. Kaava should spawn the real `git.exe` directly. It finds it once from `git --exec-path` and never goes through a shell.

**The design for "dirty / ahead-behind / conflict"**, feeding row 10 (Needs you / Failed / Done / Working / Idle):

1. **Conflict and in-progress operations take no git spawn.** Check for `MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`, `rebase-merge/` and `rebase-apply/` in the worktree's git dir (`.git/` or `.git/worktrees/<id>/`). Kaava reads them and never writes. Present means "needs you" if no agent is working on it. `u` lines in status v2 confirm unmerged paths.
2. **The branch, and ahead/behind** against the upstream, come from status v2's `# branch.head` and `# branch.ab +A -B`. Kaava's worktree branches have no upstream, so Kaava runs `git rev-list --left-right --count <base>...HEAD` (one spawn), and only when `HEAD` or `refs/` changed.
3. **Dirty:** status v2 lines `1`, `2` and `?`, with the phantom check from §4.
4. **When to run:** change notifications, not timers.
   - `ReadDirectoryChangesW` (or the supervisor's existing change-notification code from the endpoint keeper) on the **common git dir**: `HEAD`, `index` and `refs/` (non-recursive watches where possible), and `.git/worktrees/<id>/`.
   - A **recursive** watch on each worktree root. Events under ignored heavy folders (`node_modules`, `target`, `dist`) are dropped by a path filter before they wake anything. A build still sends thousands of events, so the filter must be cheap and the watcher buffer large. On a buffer overflow, Windows reports zero bytes and the whole tree must be treated as changed: one status.
   - The **Spy transcript tail**: an Edit or Write tool call names the files, so it can trigger a status for just that worktree (`git status -- <paths>` is cheaper still).
   - **Debounce** 300–500 ms after the last event, at most one status in flight per worktree, and at most two in flight across the app.
5. **The safety poll:** 60 s for the project on screen and 5 min for background projects, skipped when nothing has changed since the last status. There is none while Kaava is minimized: catch up on restore. It runs at idle priority.
6. **The budget:** the "skipped when nothing changed" test reads file times (`HEAD`, `index`, the watcher's dirty flag) without spawning git, so an idle Kaava spawns nothing. Even without the skip, 10 worktrees on these intervals make about 3 spawns a minute, roughly 0.2 % of a core. Polling every 2 s would cost about 20 %. B2 and B3 check this.

---

## Appendix A: versions and settings

- Windows 11 Home 10.0.26200. C: NTFS, 4 TB (1.86 TB free); no Dev Drive.
- `LongPathsEnabled = 1`. Defender real-time protection on, platform 4.18.26100.4; exclusions not readable without admin. Windows Search running.
- Known folders: Documents, Pictures and Desktop are redirected to `C:\Users\<user>\OneDrive\…`. The Kaava repo is in the local `C:\Users\<user>\Documents\Coding Projects` (not synced).
- git 2.51.1.windows.1; git-lfs 3.7.1; Claude Code 2.1.330; Node v22.16.0 (nvm4w); pnpm 10.20.0; cargo/rustc 1.100.0; Windows PowerShell 5.1.26100.
- **System git config:** `core.autocrlf=true`, `core.fscache=true`, `core.symlinks=false`, `init.defaultbranch=master`, `pull.rebase=false`, the LFS filter, `credential.helper=manager`.
- **Global git config:** `core.longpaths=true`, `core.excludesfile`, the LFS filter, gh credential helpers. Not set anywhere: `core.fsmonitor`, `core.untrackedCache`, `feature.manyFiles`.
- **Kaava repo** (read-only): 800 tracked files, 3111 loose objects (49.7 MiB), no packs. 13 linked worktrees in the session scratchpad. `target/` 28 GB, `apps/desktop/node_modules` 1.1 GB.
- **Experiments** in `…\scratchpad\repo-safety\`:
  - `big/` (50 000 files) and `small/` (800 files), built with Python;
  - `bench.py` (wall time through `CreateProcess`), `cpu.py` (`GetProcessTimes`), `lock_test.py`, `hold_test.py`, `lp_test.py`, `rmtest/` (Rust `remove_dir_all`).
  - Every config change was local to a scratch repo. Every fsmonitor daemon started was stopped and checked afterwards.

## Appendix B: sources

- Git: [git-worktree](https://git-scm.com/docs/git-worktree), [git-status](https://git-scm.com/docs/git-status), [git (`--no-optional-locks`, `GIT_OPTIONAL_LOCKS`)](https://git-scm.com/docs/git), [git-config](https://git-scm.com/docs/git-config), [git-gc](https://git-scm.com/docs/git-gc), [git-maintenance](https://git-scm.com/docs/git-maintenance), [git-fsmonitor--daemon](https://git-scm.com/docs/git-fsmonitor--daemon), [git-update-index (untracked cache)](https://git-scm.com/docs/git-update-index), [gitattributes](https://git-scm.com/docs/gitattributes), [git-stash](https://git-scm.com/docs/git-stash). `core.longpaths` and `core.fscache` are Git for Windows entries, read from the installed docs (`C:\Program Files\Git\mingw64\share\doc\git-doc\git-config.html`, 2.51.1).
- Git for Windows: [compat/mingw.c](https://github.com/git-for-windows/git/blob/main/compat/mingw.c) (retry and prompt logic), issues [#6545](https://github.com/git-for-windows/git/issues/6545), [#5320](https://github.com/git-for-windows/git/issues/5320), [#4361](https://github.com/git-for-windows/git/issues/4361), [#6396](https://github.com/git-for-windows/git/issues/6396).
- Claude Code: [worktrees](https://code.claude.com/docs/en/worktrees), [common workflows](https://code.claude.com/docs/en/common-workflows), [sessions](https://code.claude.com/docs/en/sessions), [settings reference](https://code.claude.com/docs/en/settings-reference). Issues [#28546](https://github.com/anthropics/claude-code/issues/28546), [#100704](https://github.com/anthropics/claude-code/issues/100704), [#106745](https://github.com/anthropics/claude-code/issues/106745) (a background `git status` on 14 worktrees of a 1.4 M-file repo, 706 git processes, kernel panics), [#98186](https://github.com/anthropics/claude-code/issues/98186), [#106243](https://github.com/anthropics/claude-code/issues/106243), [#107997](https://github.com/anthropics/claude-code/issues/107997), [#111165](https://github.com/anthropics/claude-code/issues/111165), [#99346](https://github.com/anthropics/claude-code/issues/99346), [#104311](https://github.com/anthropics/claude-code/issues/104311), [#102956](https://github.com/anthropics/claude-code/issues/102956), [#27282](https://github.com/anthropics/claude-code/issues/27282), [#13456](https://github.com/anthropics/claude-code/issues/13456), [#27718](https://github.com/anthropics/claude-code/issues/27718).
- Microsoft: [Maximum Path Length Limitation](https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation), [Dev Drive](https://learn.microsoft.com/en-us/windows/dev-drive/), [Defender performance mode](https://learn.microsoft.com/en-us/defender-endpoint/microsoft-defender-endpoint-antivirus-performance-mode), [OneDrive restrictions and limitations](https://support.microsoft.com/en-us/office/restrictions-and-limitations-in-onedrive-and-sharepoint-64883a5d-228e-48f5-b3d2-eb39e07630fa), [ReadDirectoryChangesW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-readdirectorychangesw).
- Others: [Cargo build cache](https://doc.rust-lang.org/cargo/reference/build-cache.html); [VS Code git extension, `GIT_OPTIONAL_LOCKS`](https://github.com/microsoft/vscode/blob/main/extensions/git/src/git.ts).
