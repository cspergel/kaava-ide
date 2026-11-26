# Phase 1 hands-on checklist

What to try in the test copy (identifier `ai.kaava.desktop.g7test`, built from main with
`.\scripts\ui-perf.ps1 -BuildOnly -Identifier ai.kaava.desktop.g7test`), with real Claude and your
own account. Each item says what should happen; note anything that doesn't. The plan's Task 13 has
the same list with the gates behind it (`docs/plans/2026-11-25-phase1-persistence-recovery.md`).

1. **Restore after a relaunch.**
   - Set up: three projects; two Claude tabs (one mid-turn, one at a permission prompt); two shells, one with `python` open; a split. Move the window to your second monitor and resize it.
   - Close Kaava and open it again. Then repeat with a Windows restart.
   - Should happen:
     - The window comes back on that monitor, at that size, with no flash.
     - The tabs, their order, their projects and the split are back.
     - Each shell shows its old screen, a grey `[Restored …]` line, then a new prompt. Python is gone.
     - The Claude tabs are ended, showing their last screen and a **Resume** button.
2. **Resume.**
   - Click **Resume** on the mid-turn Claude tab.
   - Should happen:
     - A fresh tab opens beside it, and Claude shows the conversation again.
     - The old tab is labelled **Before ·** and is read-only. You can select and copy text from it, and **Dismiss** closes it.
     - In Task Manager's Details tab, a normal Claude tab's command line is `claude.exe` with nothing after it. The resumed one's is `claude.exe --resume <id>` and nothing more.
3. **Fork, never a second writer.**
   - Run `claude --resume <id>` for the same conversation in Windows Terminal, then press **Resume** in Kaava.
   - Should happen:
     - Kaava refuses and offers **Fork** instead.
     - Fork opens a new conversation, and the Windows Terminal one is left alone.
4. **Not linked.**
   - Type `claude` inside a shell tab.
   - Should happen: it isn't linked, and nothing new appears.
   - On an ended Claude tab that isn't linked, **Choose conversation…** opens Claude's own picker.
5. **Brief.**
   - Click **Brief** on an ended Claude tab.
   - Should happen: the panel shows the last prompt, the tool call in flight, the files touched, the branch, and the commits and diff since the tab started.
   - A tab that never got a prompt says so.
6. **Don't save, and Clear.**
   - In a shell tab's ⋯ menu, choose **Don't save this tab's screen**, then relaunch. Should happen: the tab is back, marked not saved, with no screen.
   - In Customize, choose **Clear saved screens…**. It asks first; say yes, then relaunch. Should happen: no screens, but the tabs are back.
   - **Clear this tab's saved screen** works on one tab only.
7. **The restore modes.** In Customize, choose **Nothing**, then **Tabs**, then **Tabs and screens**, relaunching after each. Each should do what it says.
8. **Expiry.** Saved screens of tabs that ended more than 7 days ago are gone. This is hard to try by hand: just note it if an old screen ever comes back.
9. **A crash.** End `kaava-supervisor.exe` in Task Manager while a shell is printing, then relaunch. Should happen: the tabs come back, missing at most the last 30 s of output.
10. **Per-project layouts.** Give one project a split and another a single tab, with different presets (Agents, Focus). Switch between them a few times, then relaunch. Should happen: each project keeps its own split and preset, and switching restarts nothing.
11. **Isolated session.**
    - In a project that is a git repository, choose **New isolated session** in the **+** menu.
    - Should happen:
      - Claude Code runs in its own worktree, on its own branch.
      - The tab shows the worktree marker and the branch, and your main checkout is untouched.
    - Known gap: resuming such a tab lands it in a project of its own (recorded as a follow-up).
12. **Four panes and swapping.**
    - Open a four-pane grid.
    - Swap sessions in four ways: drag a tab onto a pane; right-click a tab and choose **Show in pane 1…4**; press **Alt+1…4**; use a pane header's picker.
    - Should happen:
      - Each pane keeps its own Watch only.
      - Typing goes only to the typing pane.
      - Switching feels as quick as with one tab.
13. **Folder picker.** In the sidebar's **+** path box, click **Browse…**. Should happen: Windows' folder picker opens at the folder opened last, and the folder you pick opens as a project.
14. **Speed.** Switching to restored tabs should feel like switching to live ones, and typing in a continued shell should feel as before.
15. **A monitor unplugged** between runs. Should happen: the window comes back on the remaining monitor.
