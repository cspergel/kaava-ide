# New project: a greenfield project started entirely inside Kaava (plan and as built)

> **Decided 2026-11-29 (the user).** A greenfield project starts entirely inside Kaava: **New project…** → a name and a parent folder → drop in plans and mockups → straight into the Chief of Staff.
>
> **The one exception to "Kaava's own code never runs mutating git".** Kaava may run `git init` itself, on the user's click, only in a new, empty folder that Kaava has just made for that project. Nothing else: no `add`, no `commit`, no config writes, no hooks, no remote, never in an existing folder or repository.

## 1. The flow

1. **New project…** is in the projects menu (the breadcrumb's ▾) and in Start, when the supervisor lists `project_create` in `welcome.features`. It opens the `NewProject` sheet (its own lazy chunk).
2. The sheet has:
   - **Name**, checked as it is typed;
   - **Parent folder**, by default the parent of the most recent project, with **Choose…**;
   - **Create a git repository**, checked by default;
   - a drop zone for plans (`.md .markdown .txt .pdf .docx`) and mockups (§3.3's images and HTML). A file dropped from Explorer is sent as its path; a picked one as base64, 20 MB in all;
   - **Create**.
3. **Create** sends one `project_create`. The supervisor then:
   - makes the folder;
   - runs `git init` in it if the box is checked;
   - copies the files in: plans to `docs/plans/<name>`, mockups to `docs/cos/mockups/<YYYY-MM-DD>-<screen>.<ext>`, and writes `docs/cos/mockups/index.md` with one `kaava-mockups` block (the Chief of Staff's own layout, change-requests plan §3.3);
   - adds the folder as a project (a binder) through the binders' own save;
   - records the create.

   Nothing is committed.
4. The desktop then starts a Claude tab in the folder, as the + menu does (`claude`, exactly as typed today). Once that tab is in the session list, the **Chief of Staff** sheet opens on the new project. Its draft has:
   - that tab as the lead;
   - a goal to edit ("build <name> as its plans describe");
   - the plans and mockups attached as the goal's **Brief**.

   This fills the sheet only. The user presses **Fill the composer**, reads the prompt and sends it. Kaava never types into the tab. The interview prompt gains a Brief paragraph: "read the plans first; the mockups are already in `docs/cos/mockups/`". The mockups rule (§4.1) is in it too, so the build prompt carries it as well.

## 2. The protocol (additive, behind `welcome.features`: `project_create`)

```json
{ "type": "project_create", "parent": "C:\\Work", "name": "new-app", "init_git": true,
  "files": [ { "name": "plan.md", "from": { "path": "C:\\Drop\\plan.md" }, "kind": "plan" },
             { "name": "home.png", "from": { "bytes": "<base64>" }, "kind": "mockup", "screen": "home" } ] }
{ "type": "project_created", "path": "C:\\Work\\new-app", "git": true, "binder_id": "b-1",
  "files": ["docs/plans/plan.md", "docs/cos/mockups/2026-11-29-home.png", "docs/cos/mockups/index.md"] }
{ "type": "project_create_refused", "reason": "exists", "path": "C:\\Work\\new-app", "detail": "…" }
```

- **Strict.** `init_git` is required: there is no default that runs git. `kind`, `from` and `reason` are strict enums, so a URL is never a source. The reasons are `bad_name`, `bad_parent`, `kaava_data`, `exists`, `inside_repo`, `bad_file`, `create_failed`, `no_git`, `git_failed` and `incomplete`.
- **When it is listed.** Only with binders, which means only with `state.db`. It is pushed at serve, so the `features()` lists are unchanged.
- **Where it is defined.** `crates/kaava-ipc/src/new_project.rs` holds the types, `name_problem` and `kind_of`. The fixture is `fixtures/new_project_msgs.json`, and `tests/new_project_contract.rs` checks it in both directions. The desktop's `state/newProject.ts` has the same name check, and its tests use the same cases.
- **Never from the phone.** The bridge refuses it (`bridge.rs` `rule`, the `bridge_allow.json` entry). The relay forwards neither reply.

## 3. The safety checks, in order (`crates/kaava-supervisor/src/project_new.rs`)

The create stops at the first refusal, and a refused create has made nothing on disk.

1. **The name**: a Windows-safe folder name.
   - It is not empty and has at most 64 characters.
   - It has none of `<>:"/\|?*` and no control character.
   - It doesn't end with a dot or a space, and doesn't start with a space.
   - It is not `.` or `..`.
   - It is no device name (`CON`, `PRN`, `AUX`, `NUL`, `COM0`–`COM9`, `LPT0`–`LPT9` and their superscript forms, `CONIN$`, `CONOUT$`), with or without an extension.
2. **The parent folder.**
   - It is an absolute `X:\…` path, with no `..`. UNC, rootless and drive-relative paths are refused.
   - It exists and is a folder. Links are resolved with `canonicalize`.
   - It is not inside Kaava's own data: `%LOCALAPPDATA%\Kaava`, `KAAVA_STATE_DIR` or the state folder in use. The comparison is the Windows one (case, separators), done both on the path as written and on the resolved path.
3. **The files** are read and checked whole before anything is made:
   - at most 10, each at most 20 MB;
   - the kind must match the extension;
   - a mockup's bytes must be the image its name says (the inbox's own check);
   - the name must be Windows-safe.
4. **Never a folder that exists.** Anything at the target is refused (a folder, an empty one too, or a file, in any case). The folder is made with `create_dir`, which fails if the folder appeared since the check.
5. **Never inside another repository.** A repository is refused when the parent folder or any folder above it has a `.git`. A plain folder is still allowed there, as Explorer's New folder would make.
6. **`git init`** (`git.rs` `init_new_project`):
   - The argument list is exactly `["init"]` (`INIT_ARGS`), run in the new folder with no shell.
   - The environment is this process's, with **every `GIT_*` variable removed** (in any case), and `GIT_TERMINAL_PROMPT=0`. So `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_TEMPLATE_DIR` and `GIT_CONFIG_*` can't point it at another repository.
   - stdin is null, no window opens, and git is killed after 20 s.
   - Git is not run at all unless the folder is still empty.
   - **Afterwards the folder must hold one entry: a real `.git` folder** (not a link, not a `gitdir:` file) with its `HEAD`.
   - On a failure, a still-empty folder is removed (it was Kaava's own). One that git wrote in is left, and the refusal says so.
7. **The files are copied** after the `.git` check, each with `create_new`, so no file is ever overwritten.
8. **The binder** comes from the binders' own `save` (an explicit binder named after the folder). If that fails, the reply is `incomplete`, with the folder's path.
9. **The record.** Each create gets a row in `state.db`'s `project_creates` (**migration 0026**, the next free number; renumber at merge if another lane takes it first): when, the folder, whether git ran, how many files, and the outcome (`created`, or the refusal's word). The newest 500 rows are kept.

**What `git init` itself still does.** It reads the user's global and system git config, as it would if the user typed it, so `init.defaultBranch` and `init.templateDir` apply. With the default template, `.git\hooks\` holds git's inert `*.sample` files. Kaava writes no hook and sets no config. Nothing passes `--template` or `-c`.

## 4. Gates

| ID | Gate | Test |
|---|---|---|
| NP1 | **`git init` is the only mutating git invocation, and it is reachable only from `project_create`.** <br>• `git.rs` names no other git subcommand that writes. <br>• `"init"` appears only as `INIT_ARGS`, and `init_command` passes `INIT_ARGS` only. <br>• A git process is made in `command`, `git_exe` and `init_command` only, and no other file makes one from git's path. <br>• The call chain is `ProjectCreate` → `Conn::project_create` → `project_new::create` → `create_with` → `init_new_project` → `init_with` → `init_command`, with one caller at each step. | `tests/project_create_source.rs`; the harness's static **S1i** (`rs_static.s1_init`, with its selftest) |
| NP2 | **The name and the parent are checked**, and a refusal makes nothing | `project_create.rs` `a_name_windows_refuses_makes_nothing`, `a_parent_that_isnt_an_absolute_existing_folder_is_refused`, `a_parent_in_kaavas_data_is_refused`; `new_project.rs` unit tests |
| NP3 | **A folder is never reused**: an existing folder, an empty one or a file, in any case. A repository is never made inside another repository's folder. | `an_existing_folder_or_file_is_never_reused`, `a_repository_is_never_made_inside_another_ones_folder` |
| NP4 | **The environment is scrubbed.** `GIT_DIR`, `GIT_WORK_TREE` and `GIT_INDEX_FILE` are aimed at another scratch repository, which then stays identical to the byte. The control (plain `git init` with the same environment) shows the trap is real: git writes elsewhere and leaves the folder empty. The stand-in git records exactly `init` and only `GIT_TERMINAL_PROMPT`. With the scrub turned off, both tests fail. | `git_dir_in_the_environment_never_reaches_another_repository`, `git_init_runs_exactly_init_in_the_new_folder_with_no_git_variables` |
| NP5 | **Only `.git` is left.** A stray file, a `gitdir:` file, a failing git and a hanging git (killed after the timeout) are each a refusal. A folder that isn't empty is never handed to git. | `a_git_that_leaves_anything_but_dot_git_is_a_failure` (the stand-in `kaava-test-fake-git`) |
| NP6 | **The files go where the Chief of Staff reads them.** Plans go to `docs/plans/` (two names that differ only in case become `-2`). Mockups go to `docs/cos/mockups/` with an index that `cos::look::index` reads. A bad file refuses the whole create before anything is made. | `plans_and_mockups_go_where_the_chief_of_staff_reads_them`, `a_bad_file_refuses_the_create_before_anything_is_made` |
| NP7 | **On a real server:** <br>• the feature is listed; <br>• the bridge's `project_create` is refused for its role and makes nothing; <br>• a create makes the folder, its `.git` and its plan, and the binder (in `binders`); <br>• a second create is refused `exists`; <br>• both are recorded in `project_creates`. <br>The bridge's allow-list test covers the new variant. | `a_create_on_the_server_makes_…`; `bridge_role.rs`; `bridge_contract.rs` `project_create_is_refused_for_the_bridge` |
| NP8 | **The desktop sheet fills, and never sends.** <br>• Its one message is `project_create` (the fixture's shape). <br>• On the reply, the tab is started exactly as `spawn('claude', false, path)`. <br>• The Chief of Staff opens only once that tab is there, with the brief in its draft. <br>• The composer stays empty and nothing is typed or sent until the user's own Fill and Enter. <br>• A refusal starts nothing. | `apps/desktop/src/ui/NewProject.test.tsx` |
| NP9 | **K7**: the `NewProject` chunk stays out of the main bundle, at 5 KB at most | `k7.test.ts`, `scripts/k7.mjs` |

## 5. As built (2026-11-29)

- **ipc:** `new_project.rs`, the two server variants and one client variant, the fixture and its contract test, the bridge's rule and allow-list entry, and the relay's not-forwarded list.
- **supervisor:**
  - `project_new.rs`;
  - `git.rs`'s New project section: `INIT_ARGS`, `is_git_var`, `init_command`, `only_dot_git`, `init_new_project` and `init_with`;
  - in `server.rs`, the feature (with binders), the arm, `Conn::project_create` and `record_create`;
  - migration `0026_project_creates.sql`;
  - the stand-in `kaava-test-fake-git`.
- **harness:** S1i in `rs_static.py`, listed in `harness.py list` and run by `static`, with a selftest.
- **desktop:**
  - `newProject.ts`, the main bundle's link (the feature flag and the reply reader);
  - `state/newProject.ts`, the model;
  - `ui/NewProject.tsx`, the sheet;
  - the rows in the projects menu (`BinderUi`) and in Start;
  - the overlay kind `newProject`;
  - in CosStart, `CosDraft.brief` and the Brief row;
  - in `cosPrompts`, `Brief` and `briefParagraph`.
- **Sizes:** main JS is 187.28 KB of 200 (+0.12 KB). `NewProject` is 3.66 KB, `CosStart` 5.16 KB of 6, `Start` 1.49 KB of 3 and `BinderUi` 3.98 KB of 6.
- **Not done:**
  - A picked file travels inside the one message, capped at 20 MB in all. A larger plan or mockup must be dropped from Explorer, which sends its path.
  - The sheet does not stage files in the inbox. They are copied straight into the folder Kaava has just made, since there is no project yet to stage them for.
  - Hands-on (no real Claude here): the trust question Claude Code asks in a new folder is answered in the tab by the user, as with any new folder.
