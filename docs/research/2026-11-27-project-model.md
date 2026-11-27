# R: project model (research, 2026-11-26)

The roadmap's step (Phase 1): "**R: project model.** How Paradev/Superset, VS Code workspaces and Zed model projects, worktrees and tasks. Keep it light, then design binders." This is the light survey. The design is `docs/plans/2026-11-27-project-binders.md`.

**Method.** About an hour and a half of reading public pages: product docs, READMEs and help pages. No sign-ups, no installs, nothing run. Every page was read on 2026-11-26, and each fact names its page. Facts from a mirror or a single secondary page are marked "per <source>". The repo's own docs held no earlier notes on Orca; the controller plan's survey (`docs/plans/2026-11-26-master-controller.md`, Part 1) covered Conductor and Superset as orchestrators, and this doc covers only how they model projects.

**Kaava today**, for comparison:
- A project is the folder a session started in (`SessionInfo.cwd`), compared as Windows compares paths (`apps/desktop/src/state/projects.ts`; the Kaava look's Decision 3).
- `state.db` has a `projects` table (path, name, the per-project "save screens" default), and tabs point at a project.
- Each project keeps its own preset and split (the layout record's `projects`, the Kaava look's "each project keeps its own layout").
- "New isolated session" runs `claude --worktree <name>`. Its tab stays in the project it was started from. A Resume of it lands in a project of its own, the worktree's folder (Phase 1's "Deferred").

---

## Five findings

1. **Every agent-first tool has the same two levels: a project (a repository) and, under it, one row per parallel unit of work, which is a git worktree.**
   - Zed: threads in linked worktrees "appear under the same project as their main worktree".
   - Orca: "top-level rows are projects", with worktrees nested under them.
   - Paradev: "each workspace is a Git worktree on its own branch", and "the sidebar groups agent sessions by project".
   - Conductor: repositories, then workspaces with "its own branch, git worktree, run environment".

   Kaava's sidebar already lists projects. What's missing is the grouping: a worktree should show under its repository's project, not as a project of its own.
2. **Several folders in one unit is a separate axis, and it is always just an ordered list of roots.**
   - VS Code's `.code-workspace`: `folders: [{ path, name? }]`.
   - Zed's multi-root project ("similar to VS Code's multi-root workspaces").
   - JetBrains' modules, which can be attached "from another location".
   - Orca's project as "one git repo or a related cluster".

   The folder list defines the unit, and per-folder settings sit under it. Only Zed's own agent works across all of a project's roots. **Claude Code sees the other folders only through `--add-dir`, `/add-dir` or a settings entry.** The first is a flag Kaava must not add, and the last is a config edit Kaava must not make. `/add-dir`, typed by the user, is the one route open to Kaava. Per Claude Code's [permissions](https://code.claude.com/docs/en/permissions) and [CLI reference](https://code.claude.com/docs/en/cli) pages:
   - `--add-dir <path>` at launch and `/add-dir` mid-session both add a working directory for reading and editing, and also load that folder's skills, commands and subagents;
   - `permissions.additionalDirectories` in settings grants file access only;
   - a project's `.claude/settings.json` entries apply only once its trust dialog is accepted.
3. **Layout belongs to the smallest unit, and switching swaps it whole.**
   - Orca: "each worktree owns its own tab layout", and switching "swaps the entire pane tree".
   - Zed: layout "is preserved per project".
   - VS Code: per workspace.
   - Windows Terminal's `persistedWindowLayout` saves each window's position, size and name, and its tab and pane layout with each pane's profile and directory, "but not any contents of those panes".

   Restore after a reboot never brings back a running agent:
   - Orca's daemon reattaches after an app quit, but after a reboot "you must re-run the agent".
   - Paradev "can resume the agent session for agents that support it".

   Kaava's Phase 1 already does both of these (sealed screens, then Resume on a click). Binders only need to scope that restore to one unit.
4. **Worktree setup is done by running project code, which Kaava's rules forbid.** Paradev's `setup`/`teardown`, Conductor's setup/run/archive scripts, Zed's `create_worktree` hook, and Orca's `sharedDirectories` (links to `node_modules`) all run commands or link caches when a worktree is made.
   - Kaava runs nothing by itself, writes nothing into a worktree (N6), and never links caches between worktrees (N15).
   - Worktree preparation stays with Claude Code (its own `.worktreeinclude`) and with the user.
5. **Shared config lives in the repo; personal state lives in the app.**
   - In the repo: VS Code's `.code-workspace` (optional, anywhere), JetBrains' `.idea` (shared), Paradev's `.paradev/config.json`, Conductor's `.conductor/settings.toml`, Orca's `orca.yaml`.
   - Personal state: JetBrains keeps `workspace.xml` (personal settings) out of version control. VS Code keeps open editors and layout per workspace in its own state. Paradev has a user-level `~/.paradev/projects/<repo-path>/config.json`.

   Kaava never writes into a repo, so **a binder is personal state, kept in `state.db`**. A shareable file, if ever, is an export to a folder the user picks.

Also seen: **Windows support is thin.**
- Paradev: "Windows: not yet available".
- Conductor: "a Mac app", now winding down (the controller plan's survey).
- Orca and Zed ship on Windows.

---

## VS Code: workspaces and multi-root

Sources: [Multi-root workspaces](https://code.visualstudio.com/docs/editing/workspaces/multi-root-workspaces), [What is a workspace](https://code.visualstudio.com/docs/editing/workspaces/workspaces).

- **Three kinds:**
  - a single folder (no file);
  - a multi-root workspace (`<name>.code-workspace`);
  - an untitled workspace, made when a second folder is added. VS Code "keeps an `untitled.code-workspace` file in the background", and restores it on restart until it is saved or deleted.
- **The file:**
  - `folders` is an array of `{ path, name? }`. The path is absolute or relative to the file, and "relative paths are better when you want to share".
  - Beside it: `settings`, `extensions.recommendations`, `launch` (with `compounds`) and `tasks` (only `shell` and `process` types).
  - Comments are allowed. "Save Workspace As" rewrites the relative paths.
- **Precedence:** "folder settings can override Workspace or User settings". In multi-root mode only resource-level settings apply per folder, and editor-wide ones (UI layout) are ignored there.
- **Per folder:** tasks and launch configs are found in each folder and labelled with the folder's name; `${workspaceFolder:Name}` targets one folder; Source Control lists each repository.
- **State:** open files and the editor layout are kept per workspace. Workspace trust is its own feature (not read here).
- **For Kaava:** the `folders` list is the right shape for a binder's roots. A read-only "Open a VS Code workspace…" that takes `folders[].path` and `name` would cost little (deferred in the plan). Workspace settings and tasks have no Kaava equivalent: Kaava has no settings that belong to a project's code.

## Zed: projects, worktrees, threads

Sources: [Windows & Projects](https://zed.dev/docs/windows-and-projects), [Worktree trust](https://zed.dev/docs/worktree-trust), [Parallel agents](https://zed.dev/docs/ai/parallel-agents).

- **"Worktree" in Zed means a root**, not a git worktree: "either a directory or a single file that Zed opens as a standalone 'project'". A project holds one or more of them ("Add Folder to Project", the same idea as VS Code's multi-root). Each root needs its own trust grant unless a parent's grant covers it.
- **A window holds several projects** in the threads sidebar, "browser tabs, but for repositories". Opening a folder adds a project to the current window by default (`-n` for a new window, `-a` to add, `-r` to replace).
- **Layout** (splits, tabs) "is preserved per project".
- **Parallel agents:**
  - Threads are grouped by project. Threads in linked git worktrees "appear under the same project as their main worktree".
  - A worktree picker creates or switches worktrees. New ones start at a detached `HEAD`, "so branches aren't shared by accident".
  - A `create_worktree` hook runs after Zed makes one, with `ZED_WORKTREE_ROOT` and `ZED_MAIN_GIT_WORKTREE` set.
- **Archive:** archiving a thread whose linked worktree no other thread uses saves the git state and removes the worktree from disk; restoring recreates it. (Kaava does neither: worktree removal is N9/N10 territory.)
- **Multi-root and agents:** "an agent in a single thread can read and write across all of them". Zed's own agent can do this. A CLI agent in a Terminal Thread cannot.
- **For Kaava:** group linked worktrees under the main repository's project; keep the layout per project; and the window-holds-projects shape is what Kaava's sidebar already is.

## JetBrains: projects and modules

Sources: [Projects](https://www.jetbrains.com/help/idea/creating-and-managing-projects.html), [Modules](https://www.jetbrains.com/help/idea/creating-and-managing-modules.html), [Managing projects under VCS](https://intellij-support.jetbrains.com/hc/articles/206544839), [Project settings](https://jetbrains.com/help/idea/configure-project-settings.html).

- **A project** is "the top-level container" for code, libraries, build instructions and personal settings. It groups one or more **modules**.
- **A module** has its own `.iml` and its content roots, the folders where its code lives. A module "from another location" can be attached and "the files stay where they are". This is the multi-folder axis again, at the build level.
- **Storage:**
  - directory-based (`.idea/`, the default) or the older file-based `.ipr`/`.iws`;
  - everything in `.idea` is meant for version control **except `workspace.xml`**, which holds personal settings (run configurations among them, per the help page) and which the IDE adds to the ignore list itself.
- **For Kaava:** the split between shared project files and a personal workspace file is the right line. Everything a binder holds (its tabs, its layout, which folders the user grouped) is personal, so none of it goes in the repo.

## Superset, now Paradev

Sources: [README](https://raw.githubusercontent.com/superset-sh/superset/main/README.md), [setup and teardown scripts](https://docs.paradev.com/setup-teardown-scripts) (docs.superset.sh redirects there). A Mintlify mirror of older docs (per mintlify.com, "workspace = one git branch", worktrees by default under `~/.superset/worktrees/`) is now gone (HTTP 410) and is used only where the primary pages agree.

- **The rename:** "Paradev was previously named Superset", and the CLI is still `superset`. MIT licensed.
- **Platforms:** macOS and an experimental Linux AppImage. "Windows: not yet available."
- **The model:**
  - The user adds a repository, then creates a workspace and picks its CLI agent.
  - "Each workspace is a Git worktree on its own branch, with its own terminal."
  - "The sidebar groups agent sessions by project."
  - The README says plainly that worktrees separate files but "don't sandbox processes", and merged branches can still conflict.
- **Persistence:**
  - Terminals run in a background process and keep their scrollback across app close and update.
  - After a crash or restart it "can resume the agent session for agents that support it".
  - A workspace stays on disk until deleted.
- **Lifecycle config:**
  - `.paradev/config.json` in the repository (older repositories keep `.superset/config.json`), with `setup` and `teardown` arrays of shell commands, run in the workspace's folder.
  - The commands get `SUPERSET_ROOT_PATH`, `SUPERSET_WORKSPACE_NAME` and `SUPERSET_WORKSPACE_PATH`.
  - There is a user-level override at `~/.paradev/projects/<repo-path>/config.json`, and a `config.local.json` beside the shared file (to be git-ignored).
  - Config is per project (the repository). Setup and teardown run per workspace (the worktree).
  - Paradev assigns no port ranges, so the README suggests setting them in a setup script.
- **For Kaava:** the project-then-worktree tree is the same as Zed's, and resuming agents after a restart is something Kaava already has (Phase 1). The scripts are not for Kaava (finding 4).

## Conductor

Sources: [llms-full.txt](https://www.conductor.build/llms-full.txt) (the site's own text dump), [scripts reference](https://www.conductor.build/docs/reference/scripts), [conductor.json (legacy)](https://conductor.build/docs/reference/conductor-json).

- **The model:**
  - Repositories, then **workspaces**, each with "its own branch, git worktree, run environment, and shared context folder".
  - Workspaces are named after cities, and "the city also serves as a stable name for the workspace directory".
  - The sidebar shows the PR title if there is a PR, else the branch.
- **Sessions:** a workspace starts with "its first session", and more agent chats can be added to it.
- **Lifecycle:**
  - initializing, ready, sleeping and archived;
  - archive "stop[s] the workspace's machine and hide[s] it in the app (restorable later)", and per the docs deletes the workspace's folder;
  - sleep keeps it visible and resumable.
- **Scripts:** setup (on create), run (the Run button) and archive (before archiving). They live in `.conductor/settings.toml`; `conductor.json` at the repository root is the legacy form. They run in the workspace folder, with `CONDUCTOR_ROOT_PATH` pointing at the main repository.
- **Platforms:** "Conductor is a Mac app". The controller plan's survey noted it was acquired and is winding down.
- **For Kaava:** open versus archived is a useful pair: Kaava's binders get an open/closed state with no process cost when closed. Deleting folders on archive is not something Kaava will do.

## Orca (stablyai/orca, MIT)

Sources: [README](https://github.com/stablyai/orca), [Worktrees](https://orca.dev/docs/model/worktrees), [Tabs, panes & splits](https://orca.dev/docs/model/tabs-panes-splits), [Session restore](https://orca.dev/docs/model/session-restore). (onorca.dev redirects to orca.dev.)

- **What it is:** runs many CLI agents ("any CLI agent" that runs in a terminal: Claude Code, Codex, OpenCode…). macOS, **Windows** (an `.exe` installer) and Linux, with mobile companions. MIT licensed.
- **Projects:** top-level sidebar rows; "one project = one git repo or a related cluster".
- **Workspaces:** the sidebar entry, which is a worktree, a default-branch checkout, or a **folder workspace**.
  - Within a multi-repo project group, a folder workspace "sits at the parent-folder level and binds its task source to one repo underneath".
  - Filters hide sleeping, default-branch, automation-made, CLI-made and detached workspaces.
  - A workspace can be nested under a parent from the same repository, which "does not change Git history or branches".
- **Worktrees:**
  - Orca is "worktree-native": one per feature or bug, from a start-from ref off the repository's base ref.
  - `orca.yaml`'s `worktree.sharedDirectories` shares ignored folders such as `node_modules` by linking; `.worktreeinclude` copies listed ignored files.
  - Deleting removes "both the directory and the branch (with confirmation)".
- **Layout:** "each worktree owns its own tab layout". Tab groups fill panes, and panes split into nested layouts. Switching worktrees "swaps the entire pane tree"; the pane boundaries are saved per worktree.
- **Restore:**
  - every open worktree, every split, each pane's scrollback (including output made while Orca was closed), the focused tab, and each pane's last directory;
  - a "background daemon owns the PTYs", so agents survive an app quit and are warm-reattached;
  - after a reboot, layout and scrollback come back but "you must re-run the agent";
  - closed worktrees stay closed.
- **For Kaava:** the closest model to what a binder should be. A project can be a related cluster of repositories, and folder workspaces sit beside worktrees. Kaava's supervisor already plays the daemon's part. Kaava keeps the layout per project, not per worktree: a Kaava worktree is one tab ("own copy"), not a whole screen. The shared-directory links are N15 for Kaava.

## Windows Terminal: profiles and persisted layouts

Sources: [Startup settings](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup), [Profile settings](https://learn.microsoft.com/en-us/windows/terminal/customize-settings/profile-general).

- **A profile** is a name, a `commandline`, a `startingDirectory`, an `icon` and a `tabTitle`, among others. It is a way to start something, not a group. Profiles are ordered, and the order maps to Ctrl+Shift+1…9.
- **`firstWindowPreference: "persistedWindowLayout"`** saves, on close and continually for crashes:
  - each window's position, size and **name**;
  - each tab's pane layout and each pane's profile;
  - the directory, if the shell reports it;
  - "not any contents of those panes".
- **`startupActions`** opens a fixed set of tabs and panes at launch, in the `wt` command-line format.
- **For Kaava:**
  - Phase 1 already matches persisted layouts, and goes further (screens).
  - Named windows are the WT idea closest to "a binder in its own window", deferred in the plan.
  - Profiles are the model for the roadmap's launch profiles. A binder is where a per-project launch profile will attach, but it is not a profile.

---

## Comparison

| | Unit | Several folders | Worktrees | Lifecycle scripts | Layout kept per | Restore | Config in the repo |
|---|---|---|---|---|---|---|---|
| VS Code | workspace | `folders[]` in `.code-workspace` | not modelled (Source Control lists repos) | `tasks` (run by the user) | workspace | open editors, layout | optional `.code-workspace`, `.vscode/` |
| Zed | project (in a window's sidebar) | roots ("worktrees") | linked worktrees grouped under the main one; picker makes them | `create_worktree` hook | project | layout; threads in history | settings, tasks |
| JetBrains | project | modules with content roots, attachable from elsewhere | not modelled | run configurations | project (`workspace.xml`, personal) | layout | `.idea/` minus `workspace.xml` |
| Paradev | project (a repo) | no | a workspace is a worktree on its own branch | `setup`/`teardown` | workspace | scrollback (daemon), agent resume where supported | `.paradev/config.json` |
| Conductor | repository | no | a workspace is a worktree on its own branch | setup/run/archive | workspace | archive and unarchive | `.conductor/settings.toml` |
| Orca | project (a repo or a cluster) | a project can be a cluster; folder workspaces | worktree-native; parent nesting is display only | `orca.yaml` shared dirs | worktree | layout, scrollback, reattach; no agent resume after a reboot | `orca.yaml` |
| Windows Terminal | window | no | no | `startupActions` | window | layout and profiles, not contents | none (its own `settings.json`) |
| **Kaava today** | project (a folder) | no | `claude --worktree` tabs, in the project they started from | none | project | layout, sealed screens, Resume on a click | none (`state.db`) |

## What the binder plan takes, and what it leaves

**Takes:**
- the ordered root list (VS Code, Zed, Orca);
- linked worktrees grouped under their repository's unit (Zed, Orca, Paradev);
- the layout kept per unit and swapped whole (Zed, Orca);
- open and closed, with nothing running for a closed one (Conductor's archive, Orca's closed worktrees);
- personal state outside the repo (JetBrains' `workspace.xml`).

**Leaves, by Kaava's rules:**
- lifecycle scripts and shared-directory links (N6, N15, and Kaava never acts by itself);
- making or removing worktrees outside `claude --worktree` (N3, N9, N10, N16);
- archive deleting folders;
- config files written into the repo (N6);
- `--add-dir` added to a launch (the parity rule; the user may type `/add-dir`).
