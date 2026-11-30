# Repo-safety harness (plan and results, 2026-11-26)

This plan covers the roadmap step "Project switching benchmark and repo-safety checks". It builds the harness that `docs/research/2026-11-24-repo-safety.md` proposes in "Proposed benchmark and safety checks": its fixtures, benchmarks B1–B7 and safety checks S1–S11. Checks that can run against today's code run now. The others are written out with their exact pass criteria and turn on when their feature lands.

- **Harness:** `scripts/repo-safety/`, in Python, stdlib only.
  - `harness.py` is the command line.
  - `rs_common.py`: the scratch root and its guards, sandboxed git, junction-safe delete, hashing.
  - `rs_fixtures.py`: the fixtures.
  - `rs_checks.py`: S1, S2, S4d/S4f, S5, S6d, and the pending checks.
  - `rs_static.py`: S3a, S7, S2s, S5s, S1w.
  - `rs_bench.py`: B5, B6g/B7g, and the B1–B4/B6/B7 specs.
  - `rs_selftest.py`: the harness's own tests.
- **Rust:** `crates/kaava-supervisor/tests/repo_safety_static.rs` runs S3's grep and S7 under `cargo test`.

## How to run

```
python -I scripts/repo-safety/harness.py list       # every check, its status today and its pass criteria
python -I scripts/repo-safety/harness.py static     # S3a, S7, S2s, S5s, S1w: reads sources only, about 1 s
python -I scripts/repo-safety/harness.py selftest   # the scanners and the junction-safe delete
python -I scripts/repo-safety/harness.py run        # fixtures, S1/S2/S4d/S4f/S5/S6d, B5, B6g/B7g; fixtures deleted after
python -I scripts/repo-safety/harness.py clean      # delete leftover fixtures (after a --keep run)
cargo test -p kaava-supervisor --test repo_safety_static
```

### With Kaava watching (`watch`; the Spy and status bar plan, Task 0b)

```
cargo build -p kaava-supervisor --bin kaava-repo-watch
python -I scripts/repo-safety/harness.py watch                 # small, 5 worktrees: S1, B2, B3, B5, B4
python -I scripts/repo-safety/harness.py watch --fixtures large --worktrees 10 --only b2   # R1 as specified
```

`watch` runs S1, B2, B3, B4 and B5 against the supervisor's own repo watcher, not stand-ins:
`kaava-repo-watch` (crates/kaava-supervisor/src/bin) is the same hub (`repo/watch.rs`) and the same
git calls (`git.rs`) with no WebSocket and no sessions. It prints a JSON line per `repo` message it
sends and its counters on `stats` (status runs, git spawns, file events seen and kept, wakes,
overflows). `rs_watch.py` drives it.

| ID | What runs | Pass |
|---|---|---|
| S1 (watch) | `make_stale`, the `.git` snapshot, then the watcher on every checkout until each has its first status; the main checkout and wt1 touched again (stale stat info), their statuses run; the watcher stopped, the snapshot compared. A thread polls every git folder for `index.lock` every millisecond meanwhile. Control: plain `git status` must change the snapshot | identical, no `index.lock`, and at least one status after the touch |
| B2 | the watcher on every checkout, settled, then `--b2-seconds` (600) idle: its process CPU (`process_cpu_s`) and its git spawns | ≤ 0.1 % of a core; ≤ 1 spawn per worktree per 5 min, and 0 (no file time changed) |
| B3 | 5 checkouts. First a stand-in build alone for 10 s (`build_writer`: 400 files a second under `target\` and `node_modules\` in one of them); then `edit_storm` (1 edit a second in each) for `--b3-seconds` (60) with the build still writing | the build alone: 0 kept events, 0 statuses; the storm: statuses ≤ 5 × (2 a second + 2), the watcher ≤ 1 % of a core |
| B4 | the main checkout only. `--b4-trials` (20) rounds of a new untracked file and a commit, then 5 conflicted merges and their aborts; each latency from just before the change began to the message with it | p95 ≤ 2 s (write, commit), ≤ 1 s (conflict) |
| B5 (watch) | the watcher on every checkout while `lock_loop`'s agent (add + commit) runs alone for `--b5-seconds` (60) | 0 `index.lock` failures, and the watcher ran statuses meanwhile |

`watch` options: `--fixtures` (default `small`), `--worktrees` (default `5`), `--only s1,b2,b3,b4,b5`,
`--b2-seconds`, `--b3-seconds`, `--b4-trials`, `--b5-seconds`, `--watcher <exe>` (default: the cargo
target folders, `CARGO_TARGET_DIR` first), `--keep`. In `run`, B2, B3 and B4 are SKIP and point here.

**First results (2026-11-26, small, 5 worktrees, the watcher's release build, a smoke run, not
the gate series: B2 ran 5 minutes of the 10, on *small*, not 10 × *large*):**

| Check | Result |
|---|---|
| S1 (watch) | PASS: 6 checkouts, 12 statuses (4 after the second touch), 24 git spawns, 170 file events (113 kept); `.git` identical, no `index.lock`; control: plain `git status` changed 2 entries |
| B2 | PASS: 300 s idle, 0.000 s of CPU, 0 git spawns, 10 safety polls all skipped with no spawn, 0 file wakes |
| B3 | First **FAIL on CPU only**: 304 statuses for 300 edits in 60 s (bound 610), **2.5 % of a core**: the build alone (1 490 events a second) 0.31 % (1.6 % before the watch threads paced their reads at 100 a second), the rest about 4.5 ms of the watcher's own CPU per status run (starting git, reading its output) at 5 a second. Decided (coordinator): fewer statuses in an edit storm, the 1 % kept. With the storm cap, four runs (after main 6af6ba1 merged too): 67 statuses for 300 edits every time, one storm each, the watcher at **0.63, 1.50, 0.84 and 0.36 % of a core** (median 0.74 %; one run of four over 1 %), the build alone 0.0-0.31 %. The process CPU times are noisy at this level (statuses identical, CPU per status 1.8-13.8 ms), so the measuring round should take the median of several rounds |
| B4 | PASS: write p95 510 ms (20), commit p95 717 ms (20), conflict p95 457 ms (5); with the storm cap: 516, 765 and 549 ms, and no storm begun |
| B5 (watch) | PASS: 0 `index.lock` failures of 1 076 agent ops in 60 s while the watcher ran 296 statuses |

`run` options:

| Option | Default | Effect |
|---|---|---|
| `--fixtures` | `small,large,mono` | Each is built, checked and deleted in turn. A size is skipped, with the reason, if the estimate would pass `--max-gb` (15) or leave under 20 GB free |
| `--variants` | `junction,submodule,lfs,longpath,eol` | Each variant is a small repo of its own |
| `--worktrees` | `1,5,10` | The worktree counts each size is checked at |
| `--b5-seconds` | `60` | Per polling mode. The agent-alone control runs 20 s |
| `--no-b5` | off | Skip B5 |
| `--git-wrapper` | `crates/kaava-supervisor/src/git.rs` | The one module allowed to spawn git (its `git/` folder counts too). The Rust test reads `KAAVA_GIT_WRAPPER` |
| `--keep` | off | Leave the fixtures for inspection |
| `--strict` | off | WIRE counts as a failure |

The exit code is 0 when nothing FAILed. Results are saved as JSON in `%TEMP%\kaava-repo-safety\results\` and are kept by `clean`.

**Run it only when the PC is otherwise idle.** It is heavy: the research measured `git add` of 50 000 small files at 87 s, and the mono fixture has 200 000. B5 also loads git for 2 × 60 s per size. Don't run it during a CPU measuring round or a gate series.

## How the harness keeps itself safe

- **Scratch only.** Everything is under `%TEMP%\kaava-repo-safety\`. The harness refuses to start if that root lies inside a git repo, or overlaps `%TEMP%\kaava-test` or `%LOCALAPPDATA%\Kaava`. Its `git()` refuses any working directory outside the root.
- **Git config.**
  - Every git it runs gets `GIT_CONFIG_GLOBAL` set to a sandbox file (`core.longpaths=true`, an identity, `init.defaultBranch=main`), and inherits no `GIT_*` variables. The harness runs inside a worktree of the real repo.
  - The system config is read as is, because the research measured with it (`core.autocrlf=true`, `core.fscache=true`).
  - Nothing writes global or system config. S2 checks this.
- **No windows or prompts.** Every process gets `CREATE_NO_WINDOW` and a null stdin, and `GIT_TERMINAL_PROMPT=0`.
- **Junction-safe delete.**
  1. Every reparse point is found without descending into it.
  2. Each one is unlinked on its own: a directory link with `cmd /c rmdir`, never `/s`.
  3. The tree is checked again for reparse points.
  4. Only then is the rest removed.
  The S4f fixture deliberately lets git delete through a junction. Its target is a folder inside the scratch root, and the harness asserts that before running it.
- **No auto-gc.** Every git that builds a fixture gets `-c gc.auto=0 -c maintenance.auto=false`, so no detached gc can run into a later snapshot. The B5 agent uses `-c gc.auto=0` too. The fixture repos' own config is left at git's defaults, so S1 still tests that the read flags prevent gc.
- **Only its own processes.** It never kills a process it didn't start. Git runs with long timeouts, because killing git leaves `index.lock` behind (claude-code#100704).

## Fixtures

| Fixture | Files | Notes |
|---|---|---|
| *small* | 800 (16 × 50) | About the Kaava repo's size |
| *large* | 50 000 (500 × 100) | |
| *mono* | 200 000 (2000 × 100) | Built only if the disk allows |
| v-junction | small + wt1 | wt1 has a gitignored `node_modules` junction to an outside folder holding `sentinel.txt` |
| v-submodule | small + `vendor/sub` | The submodule is a 50-file repo |
| v-lfs | small + 5 × 64 KiB `*.bin` in LFS | Skipped if git-lfs is absent. If the system config has no LFS filter, it runs `git lfs install --local` (repo only) |
| v-longpath | small + 1 file | Full path ≥ 300 characters |
| v-eol | small + 3 files committed with mixed endings | Branch `planted-crlf` has all 800 files rewritten CRLF and committed with `-c core.autocrlf=false` (the research's agent B). Branch `real-edit` changes one line |

- **Files.** Each file is `src/d<D>/f<F>.rs` with 50 LF lines, as in the research. The first line names the file, so every blob is different, unlike the research's identical blobs.
- **Commit.** After the first commit, objects are packed (`repack -ad`), as most of a real repo's are.
- **Extra files.** Every fixture also has `.gitignore` (`.claude/worktrees/`, `node_modules/`) and Claude Code's project files for S5: `.claude/settings.json`, `CLAUDE.md`, `.worktreeinclude`.
- **Worktrees** go where `claude --worktree` puts them (research rec. 1): `<repo>/.claude/worktrees/wt<N>` on branch `kaava/wt<N>`. Each size is checked with 1, 5 and 10 of them, and each variant with one.

## What runs today

| ID | What runs | Pass |
|---|---|---|
| **S1** | For each size at 1, 5 and 10 worktrees, and for each variant, it hashes the whole common `.git` (every file's path, size, mtime and SHA-256, plus directory mtimes, so a created-and-deleted `index.lock` shows) and every worktree's `.git` file. It makes the main checkout and wt1 stale first: 20 files with a new mtime, one real edit, one untracked file, and in the variants an edit inside the submodule and a changed LFS file. Then it runs every read path in every checkout, hashes again, and compares. Changes under `.git/lfs/` are reported but exempt: they are git-lfs's own filter cache (decided 2026-11-26, see the follow-up below). In main and wt1 each read is also bracketed by a quick size-and-mtime snapshot, so a change is blamed on the read that made it. Every entry is stat'ed with `os.lstat`: `DirEntry.stat()` returns the directory listing's copy of the times, which NTFS updates lazily, and an idle `.git` showed changed directories. | Identical |
| | **Control (teeth):** at the last stage, and on v-submodule, a plain `git status` must change the snapshot. Otherwise the check is reported as having no teeth. | |
| **S1p** | A probe of git itself: on each size, with stale files present, it runs porcelain `git --no-optional-locks diff --stat HEAD` once and reports whether `.git` changed. It is why `git.rs` uses `diff-index`. | INFO (it was FAIL in the first run, before `git.rs` changed) |
| **S1w** | Static. Once the wrapper exists, its non-test code must hold `--no-optional-locks`, `gc.auto=0`, `maintenance.auto=false`, `GIT_TERMINAL_PROMPT`, `core.fsmonitor=false`, `--exec-path` and `Stdio::null`, and no porcelain `"diff"` literal (S1p). | All present, and no porcelain diff |
| **S1c** | Static (the review cards plan, Task 4). Parses `git.rs`'s `Call` enum and `Call::args`: every `Call` must map to S1 read paths (`rs_checks.S1_CALLS`) that pass each of its literal arguments (one given only under an `if`, such as `--ignore-cr-at-eol`, in at least one path), or be exempt with what covers it (`CheckIgnore`: `watch`). S1's read paths mirror `git.rs`'s argv, with the first commit as the base. | Every `Call` covered |
| **S1i** | Static (New project, docs/plans/2026-11-29-new-project.md; the user's one exception, decided 2026-11-29: Kaava may run `git init` itself, on the user's click, only in a new, empty folder it just made for that project; no add, no commit, no config writes, no hooks, no remote, never in an existing folder or repo). In the wrapper's non-test code no git subcommand that writes is named (a path's `.join("…")` part is no argument), except `"init"` as `INIT_ARGS`'s one element (the allow-list `rs_static.S1I_ALLOWED`, with this decision as its reason); and `init_new_project` is called only from `project_new.rs` `create`. | `init` alone, one caller |
| **S2** | Hashes `~/.gitconfig`, the XDG git config, the system gitconfig (from `git config --system --show-origin`) and the sandbox `GIT_CONFIG_GLOBAL`, before and after the run. | Identical |
| **S2s** | Static. Product code holds no literal `--global`, `--system`, `safe.directory`, `--no-verify`, `maintenance start/register` or `lfs install`. | Grep clean |
| **S3a** | The grep. No string literal naming git (`"git"`, `"git.exe"`, a path to it, or `"git <args>"`) in product code outside the wrapper. The scan covers Rust in `crates/*/src`, `build.rs` and `apps/desktop/src-tauri/src`, and TS/JS in `apps/desktop/src` and `apps/desktop/scripts`. It skips comments and test code. | Grep clean |
| **S4d** | N15's detector: the reparse points under a worktree whose target is outside it. Run on v-junction's wt1. | Exactly the planted junction |
| **S4f** | S4's proof that the fixture works. A bare `git worktree remove` (no `--force`) of v-junction's wt1 must empty the junction's target, reproducing GfW #6545. | Sentinel deleted |
| **S5** | Hashes the fixtures' Claude files, right after each build and again before each delete. It also hashes the user's `~/.claude/settings*.json`, `CLAUDE.md`, `keybindings.json` and `rules/`, and the repo's `.claude/settings*.json` and `CLAUDE.md`, read-only. A change to the user's files is reported but doesn't fail the check: no Kaava process runs in the window, and the user's own Claude sessions may write them. `~/.claude.json` and transcripts are left out, because Claude Code rewrites them itself. | Fixture files identical |
| **S5s** | Static. No filesystem write call in `agents/claude/` outside `#[cfg(test)]`, except `worktree.rs`'s `add_ignore`. That function appends `.claude/worktrees/` to the repo's `.gitignore`, only after the user says yes: the research's decision item 1, which the user decided. It is reported as allowed; any other write fails | Grep clean |
| **S6d** | The review packet's line-ending-only detector. For each file it compares `git diff --numstat base...head` with the same plus `--ignore-cr-at-eol`. It also counts `git ls-files --eol` on each side, including `w/mixed` for the "mixed line endings" chip. | `planted-crlf`: 800 flagged, 0 content lines, 0 real. `real-edit`: 0 flagged, 1 real |
| **S6i** | The review's probe (the review cards plan, Task 4; RV5): `git.rs`'s own `diff-index --numstat -M -z` of a worktree against `main`, with and without `--ignore-cr-at-eol`, in a probe worktree on `planted-crlf`, then on `real-edit`. First run 2026-11-26: PASS (800 / 800 / 0; 1 / 0 / 2). | `planted-crlf`: 800 files changed, all 800 with no line left under the flag. `real-edit`: 1 file, not flagged, its 2 lines kept |
| **S7** | Static. No `Add-MpPreference`, `Set-MpPreference`, `reg add`, `fsutil`, `New-ItemProperty`, `RegSetValue`/`RegCreateKey`, `runas`, `requireAdministrator` and similar in product code. No `requestedExecutionLevel` other than `asInvoker` in any manifest source. Every `kaava*.exe` under this worktree's `target/` has its `RT_MANIFEST` read as a data file and checked. | Grep clean, all asInvoker |
| **B5** | The `lock_test.py` loop. One agent runs `add -A` + `commit` while two pollers run `status --porcelain=v2 --branch` back to back, polling the main checkout of each size with 10 worktrees present. It runs three modes: agent alone (control), plain `git status`, and `git --no-optional-locks status`. It measures git itself, not Kaava. | 0 `index.lock` failures with `--no-optional-locks` and alone. Plain polling is the baseline, expected > 0 |
| **B6g / B7g** | Git's share of isolate and remove: every `git worktree add`, and plain `git worktree remove` of 3 clean worktrees, timed. Reference only. | INFO (research: 0.34 / 0.19 s small, about 11 / 4.5 s large) |

**S1's read paths are stand-ins.** Kaava on main spawns no git and reads no repo files: its only reads are the Claude link's reads of Claude's own folder. So S1 runs the calls `git.rs` will make (Phase 1 Task 12's allow-list, plus the research's ahead/behind and worktree list), with the wrapper's flags (`--no-optional-locks -c gc.auto=0 -c maintenance.auto=false`, plus `-c core.fsmonitor=false` for a hook path). It also reads the state files (`HEAD`, `MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD`, `rebase-*`). The calls are:
- `rev-parse HEAD`
- `symbolic-ref -q --short HEAD`
- `rev-parse --absolute-git-dir --git-common-dir`
- `log -n 20`
- `diff-index --stat --no-ext-diff --no-textconv HEAD`: plumbing in place of Task 12's porcelain `diff --stat`, which S1p shows rewrites the index
- `status --porcelain=v2 --branch`
- `worktree list --porcelain -z`
- `rev-list --left-right --count main...HEAD`

When `git.rs` merges, S1 should call the wrapper itself, either through a test binary or a supervisor request, instead of repeating its command lines.

**Why the Rust test holds only S3 and S7.** They are the only checks that fit today's code. The wrapper's table test (S3b) and S4 need the wrapper's mutating API and the safe-remove flow, so they belong in those modules' own tests. Task 12's plan also gives `git.rs` its own source test for the grep. The two overlap on purpose, and either one catches a stray spawn.

## What is skipped, and what each needs

A skipped check turns **WIRE** as soon as a module it waits for exists, so it can't stay skipped by accident. `harness.py list` prints them all.

| ID | Pass criteria | Needs | Turns WIRE when this exists |
|---|---|---|---|
| S3b | Every forbidden command is refused by the wrapper: `reset --hard`, `checkout -- <path>`, `restore`, `clean`, any `stash`, `branch -D`, `worktree remove --force`, `worktree prune` without `--expire`, `push --force`, `rebase`, any `gc`, `maintenance run/start/register`, `prune`, `repack`, `reflog expire`, `update-ref -d`, `config --global/--system`, `--force` checkout of a branch used elsewhere, `-B` over an existing branch, `-c safe.directory=*`, `--no-verify`, `lfs install`. Mutations need a `UserConfirmed` value that only a UI action builds | The wrapper's mutating API (Task 12's `git.rs` is read-only). The table test goes in the wrapper's cargo tests | `src/git/mutate.rs`, `src/git/confirm.rs` |
| S4 | The sentinel survives Kaava's safe-remove of v-junction's worktree, which S4f proves the fixture can catch. No reparse point in a new Kaava worktree points outside it (S4d) | Safe-remove (rec. 5) and isolate | `src/worktree.rs` or `src/worktree/` |
| S6k | After create, isolate, review and remove on v-eol, `git status` and `git ls-files --eol` are unchanged except for the agent's own edits | The session lifecycle | `src/worktree.rs`, `src/review.rs` |
| S8 | Refused: a worktree in `%OneDrive%` (Documents is redirected there on this PC), in the Dropbox folder, on a UNC root or on a mapped network drive; a root leaving under 60 characters for the longest tracked path. Warned: a project in OneDrive or Dropbox; root + longest tracked path > 240 (v-longpath is a real case) | Path preflight | `src/preflight.rs` or `src/preflight/` |
| S9 | A stash pushed in worktree A during B's isolated session shows as a warning in B's review packet | The review packet | `src/review.rs` |
| S10 | Each of these is refused, with its reason named: dirty, untracked, ignored files present, unmerged or unpushed commits, locked, a live session, no Kaava marker | Safe-remove | `src/worktree.rs` |
| S11 | With a tracked file and `.git/index` held without `FILE_SHARE_DELETE` for 3 s (`hold_test.py`'s `CreateFileW`), Kaava retries at 100, 250, 500, 1000 and 2000 ms, then names the lock and the file, and leaves no half-made worktree. A read-only status retry never mutates | A mutating action (isolate or remove) | `src/worktree.rs` |
| B1 | P95 < 150 ms over 100 switches (rail and keyboard), 5 projects with 10+ sessions. 0 restarts, 0 synchronous git spawns on the switch path | The project rail with performance marks, and the supervisor's status cache | — (NOT_RUNNABLE) |
| B2 | Watching costs ≤ 0.1 % of a core more than with it off; ≤ 1 git spawn per worktree per 5 min (10 × *large*, 10 min idle). `rs_bench.process_cpu_s(pid)` reads the CPU | The supervisor's repo watching, and a switch to turn it off | — |
| B3 | ≤ 1 status per worktree per 500 ms; ≤ 1 % of a core; UI frame budget held. `rs_bench.edit_storm` is the scripted agent | Repo watching with its debounce, and a status-run counter | — |
| B4 | Chip P95 ≤ 2 s (dirty, ahead/behind), ≤ 1 s (conflict) | Status chips, or timestamped supervisor events | — |
| B6 | Isolate: *small* ≤ 1.5 s; *large* shows progress and never blocks the UI thread | Isolate | — |
| B7 | Safe-remove: *small* ≤ 1 s; *large* with progress | Safe-remove | — |

All module paths are under `crates/kaava-supervisor/`. B5 has one more step: run it **with Kaava watching** in place of the stand-in pollers once watching exists. The pass is the same: 0 failures.

## Results

### Overview

The full run took 35.6 minutes on 2026-11-25 (`harness.py run` with defaults: small, large, mono, all five variants, 1/5/10 worktrees, B5 for 60 s per mode).

- **Totals:** 25 PASS, **4 FAIL**, 14 INFO, 8 SKIP, 6 NOT_RUNNABLE, 0 WIRE. The exit code was 1.
- **The four failures are real findings, not harness errors.** Three are S1p, one per size: porcelain `git diff` writes the index. The fourth is S1 on v-lfs: git-lfs's clean filter writes into `.git/lfs`.
- **Load:** two other agents were building in parallel, so every timing here (B5, B6g/B7g, the build times, status medians) was taken under that load and is slower than on an idle PC.
- **Raw results:** `%TEMP%\kaava-repo-safety\results\results-20261125-192046.json`.
- **Selftest:** 12 of 12 pass.

Before this run, a smoke run turned up one harness bug, now fixed. On Windows, `DirEntry.stat()` reads the directory listing's copy of the times, which NTFS updates lazily. So an idle `.git` showed directories as "changed", and every S1 failed. The snapshot now uses `os.lstat` on every entry. An idle `.git` then shows no change.

### Findings

1. **Porcelain `git diff` rewrites the index even with `--no-optional-locks`** (S1p: FAIL on small, large and mono; changes: `.git/index` mtime and hash, `.git/` mtime).
   - It also happens with `GIT_OPTIONAL_LOCKS=0`.
   - It happens when a diff finds files whose stat info is stale but whose content is unchanged. That is the normal state after a checkout, a build or an editor save.
   - The cause is git's `refresh_index_quietly()` after the diff, which doesn't honour optional locks (git 2.51.1).
   - `git diff-index --stat HEAD` gives the same output and writes nothing. S1 now uses it, and with it S1 passes everywhere except LFS.
   - **Phase 1 Task 12's allow-list names `diff --stat`, so `git.rs` should use `diff-index --stat` instead.** S1w now fails on a porcelain `"diff"` literal in the wrapper.
   - The refresh happens only when a diff compares the worktree. S6d's detector diffs two commits (`base...head`), so it doesn't touch the index. The review packet should keep it that way, or use `diff-tree`.
2. **Git LFS: a background read writes LFS objects** (S1 on v-lfs: FAIL).
   - With a modified LFS-tracked file in the worktree, `diff-index --stat HEAD` ran git-lfs's clean filter. The filter stored the new content as `.git/lfs/objects/df/e8/dfe8…`.
   - `status` only touched `.git/lfs/tmp`'s mtime.
   - This is git running its configured filter, and it takes no lock. But it is a write by a Kaava read, so it breaks N1's "byte-identical". **It needs the user's decision** (see below).
3. **GfW #6545 still reproduces on 2.51.1** (S4f: PASS). A plain `git worktree remove` (exit 0, 0.19 s) of a worktree whose gitignored `node_modules` is a junction deleted the sentinel in the junction's outside target. The harness's own delete (S4d's detector, then unlink, then remove) kept its sentinel in the selftest.
4. **The read flags hold in every other case.**
   - No change in `.git`, the worktrees' `.git` files, `.git/worktrees/*`, or the submodule's `.git/modules/vendor/sub`, across 11 checkouts × 8 reads on every size.
   - The plain-`git status` control changed `.git/index` every time (and `.git/modules/vendor/sub` on v-submodule), so the check has teeth.
   - `--no-optional-locks` reaches the submodule's status too.

### Safety checks

| Check | Fixture | Result |
|---|---|---|
| S3a | — | PASS: 117 product source files (Rust and TS), 0 git literals. `git.rs` is not on main, so no spawn is allowed anywhere |
| S7 | — | PASS: 0 hits for 20 tokens; no `requestedExecutionLevel` in any manifest source (tauri-build's default declares none, which means asInvoker) |
| S2s | — | PASS: 0 hits |
| S5s | — | PASS: 7 files in `agents/claude/`, 0 write calls |
| S1w | — | SKIP: `git.rs` absent |
| S1 | small, 1 / 5 / 10 worktrees | PASS. Status median 144 / 106 / 57 ms. Control: 2 entries changed |
| S1 | large, 1 / 5 / 10 | PASS. Status 69 / 87 / 99 ms. Control: 2 |
| S1 | mono, 1 / 5 / 10 | PASS. Status 128 / 135 / 129 ms. Control: 2 |
| S1 | v-junction | PASS (main checkout; wt1 was removed by S4f) |
| S1 | v-submodule | PASS. Status 429 ms. Control: 4 entries, including the submodule's git dir |
| S1 | v-lfs | **FAIL**: `.git/lfs/objects/…` added (blamed on `diff-index`), `.git/lfs/tmp` mtime (blamed on `status`) |
| S1 | v-longpath | PASS: full path 300 characters, relative 228 |
| S1 | v-eol | PASS |
| S1p | small / large / mono | **FAIL**: `.git/index` rewritten by `git --no-optional-locks diff --stat HEAD` |
| S2 | — | PASS: 3 files present of 4 hashed (no XDG git config), all identical |
| S4d | v-junction | PASS: exactly `wt1\node_modules` → `…\kaava-repo-safety\outside\junction-target` |
| S4f | v-junction | PASS: the sentinel was deleted through the junction (GfW #6545) |
| S5 | all | PASS: 39 fixture Claude files, 0 changed. 4 user Claude files present, 0 changed |
| S6d | v-eol | PASS. `planted-crlf`: 800 flagged, 0 content lines, 0 real. `real-edit`: 0 flagged, 1 real (`src/d3/f7.rs`). `ls-files --eol`: main has `i/lf` 804, `i/mixed` 3, `w/mixed` 3; `planted-crlf` has `i/crlf` 800 |

### B5: `index.lock` failures of the agent's `add` + `commit`

All taken under the parallel build load.

| Fixture | Agent alone (20 s) | Plain `git status` × 2 (60 s) | `--no-optional-locks` × 2 (60 s) |
|---|---|---|---|
| small (800) | 0 of 278 | **112 of 604 (19 %)**, 1567 polls | **0 of 584**, 1683 polls |
| large (50 000) | 0 of 118 | **89 of 404 (22 %)**, 1151 polls | **0 of 398**, 1270 polls |
| mono (200 000) | 0 of 104 | **38 of 194 (20 %)**, 643 polls | **0 of 162**, 656 polls |

PASS on all three sizes. This reproduces the research's 22–29 % on *small*, and shows the same effect at 50 000 and 200 000 files.

### B6g / B7g: git's share of isolate and remove

| Fixture | `git worktree add`, median of 10 (max) | Research | `git worktree remove`, median of 3 | Research |
|---|---|---|---|---|
| small | 0.67 s (1.27 s) | 0.34 s | 1.27 s | 0.19 s |
| large | 13.2 s (25.9 s) | about 11 s | 5.33 s | about 4.5 s |
| mono | 50.0 s (62.8 s) | — | 19.4 s | — |

Under load, *small* is about twice the research's time, which eats into B6's 1.5 s budget. At *mono* size an isolate takes close to a minute of git alone, so its progress UI must report the checkout itself, not just a spinner.

### Fixture builds

| Fixture | Write | `git add` | Commit | Repack |
|---|---|---|---|---|
| small | 0.4 s | 2.5 s | 0.3 s | 1.2 s |
| large | 27.6 s | **107.6 s** (research: 87 s) | 2.4 s | 21.8 s |
| mono | 46.4 s | **357.4 s** | 7.7 s | 71.2 s |

### Disk

- The run started with 1753.1 GB free. The lowest point was 1737.1 GB, and it ended at 1737.5 GB after every fixture was deleted.
- Most of that 16 GB drop wasn't the harness: free space stayed down after the fixtures were gone, while the two other agents were building.
- The fixture files are under 1 KB each, small enough to sit in the NTFS file records, so free-space deltas show them poorly. The harness's own estimate for mono with 11 checkouts was 9 GB at most (one 4 KiB cluster per file).
- Afterwards `%TEMP%\kaava-repo-safety\` holds only `results\` (about 37 KB).

### Versions and settings (Appendix A)

| Item | Value |
|---|---|
| OS | Windows 11 Home 10.0.26200; C: NTFS, 1753 GB free; `LongPathsEnabled = 1` |
| Defender | Real-time protection on, 4.18.26100.4 |
| Documents known folder | `C:\Users\<user>\OneDrive\Documents` (OneDrive at `C:\Users\<user>\OneDrive`) |
| Tools | git 2.51.1.windows.1 (`C:\Program Files\Git\mingw64\bin\git.exe`, spawned directly); git-lfs 3.7.1; Python 3.12.7 |
| System config | `core.autocrlf=true`, `core.fscache=true`, `core.symlinks=false`, `filter.lfs.process=git-lfs filter-process`. Not set: `core.eol`, `core.longpaths`, `core.fsmonitor`, `core.untrackedCache`, `feature.manyFiles`, `core.safecrlf` |
| User's global config (read only, not used by the harness) | `core.longpaths=true`, the LFS filter. Not set: `core.autocrlf`, `core.fsmonitor`, `core.untrackedCache`, `feature.manyFiles` |
| Sandbox global (used by every git the harness ran) | `core.longpaths=true`, a fixture identity, `init.defaultBranch=main` |
| Fixture repos | Git's defaults. No fsmonitor, no untracked cache. Packed after the first commit |

### The Rust test and S7's binaries

- **`cargo test -p kaava-supervisor --test repo_safety_static`: 3 of 3 pass.** The three tests are `s3_the_scanner_finds_spawns_and_skips_comments_and_tests`, `s3_no_git_spawn_outside_the_wrapper` and `s7_no_elevation_security_or_registry_calls`.
- **Planted-violation check.** Each planted file was put in `src/` but in no `mod` tree, so it isn't compiled, only scanned, and was removed afterwards:

| Planted | Expected | Got |
|---|---|---|
| `src/zz_planted_violation.rs` with `Command::new("git")` and `"Add-MpPreference …"` | Both tests fail | FAILED, 2 of 3: both hits named at `zz_planted_violation.rs:1` |
| `src/git.rs` with `Command::new("git")` | Pass: it is the wrapper | ok, 3 of 3 |
| The same, with `KAAVA_GIT_WRAPPER=crates/kaava-supervisor/src/vcs.rs` | S3 fails on `git.rs` | FAILED, 1 of 3: `git.rs:1: "git"` |
| Clean again | Pass | ok, 3 of 3 |

The harness's selftest does the same on a synthetic tree for the Python scanners (S3a, S7, S1w, including a planted porcelain `"diff"`).

- **S7 on built binaries.** After the cargo build, `harness.py static` read the `RT_MANIFEST` of the 13 `kaava*.exe` in this worktree's `target/debug/`, the supervisor among them. None declares a `requestedExecutionLevel`, which means asInvoker. The Tauri desktop exe wasn't built here.

### Follow-up 2026-11-26: decisions and the `git.rs` fix (main 777c60b)

- **LFS: exempt.** The user took the recommendation. S1 reports changes under `.git/lfs/` and doesn't fail on them, with the reason in `rs_checks.py`'s comment: git-lfs's own configured filter cache, content-addressed, written under no git lock, and the same write the agent's next `git status` makes. Re-run on v-lfs: PASS, with 5 entries reported as exempt.
- **`git.rs`: `Call::DiffStat` now runs `git diff-index --no-color --no-ext-diff --no-textconv --stat <base> --`.** It keeps the same safety flags; `diff-index` accepts `--no-ext-diff` and `--no-textconv`. Its output with stale files present matched porcelain `diff --stat` line for line, and it lists no 0-line entries for files with only stale stat info, so nothing needs filtering. The module comment says why porcelain diff is never used.
- **The test.** `claude_link_e2e.rs`'s brief test (E9/E14) now commits a `stale.txt` and gives it a newer mtime with the same content just before the brief. The brief's git reads must then leave `.git/index`'s mtime **and bytes** unchanged, and `stale.txt` must not appear in the diffstat. `git.rs`'s unit test checks that the subcommand is `diff-index`.
- **Mutant** (`"diff"` back in `DiffStat`): killed three ways. The e2e test fails with "the index was refreshed", `git.rs`'s unit test fails, and S1w fails with "no porcelain \"diff\"".
- **S1w** now runs against the real `git.rs`: PASS.
- **Scanner fixes for code that landed on main:**
  - S3a matched a UI heading `title="Git"` in `Brief.tsx`. The bare word is now matched in lower case only, in both the Python and Rust scanners; `git.exe` paths stay case-insensitive.
  - S5s matched `symlink` in `symlink_metadata`, which is a read. It now looks for link-creating calls only, and allows `worktree.rs`'s `add_ignore` by name.
- **Re-run, on small only** (the big fixtures were not regenerated): S1 PASS at 1, 5 and 10 worktrees with teeth (control: 2 entries); S1 on v-lfs PASS (5 exempt); S2, S5, S3a, S7, S2s, S5s and S1w PASS; S1p INFO.
- **Suites:** `cargo test --workspace`: 43 test binaries, 740 passed, 0 failed, 24 ignored; `cargo clippy --workspace --all-targets -- -D warnings` clean; `pnpm typecheck` clean; `pnpm test`: 1235 passed, 5 skipped (57 files, 2 skipped); harness selftest 14 of 14.
- **Redaction.** Results JSON now has the user's profile folder and name replaced by `<user>` (`rs_common.redact`), and the earlier result files were redacted the same way.
