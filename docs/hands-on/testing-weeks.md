# Testing weeks (from 2026-11-30): the order

You use Kaava as your daily driver for two weeks and test it in short sittings of about 20 minutes. This page is the order. Each step points at the detailed steps in the other files here.

**Tell Claude whatever felt off,** even when it's vague: "the rail felt slow", "couldn't find X", "this word is confusing". Each one becomes a fix, and the test copy is rebuilt with it. Say **"update test"** to get the newest copy.

The markers used in those files:
- **[Safe]** needs no real Claude.
- **[Safe until Enter]** fills the composer but sends nothing.
- **[Real Claude]** costs tokens. Plugins and hooks stay off in the test folders.

## Sitting 1: daily driver basics [Safe, then your real work]
- Open your real projects as binders. Use tabs, the 2-, 3- and 4-pane splits, and the presets.
- Restart: quit with Ctrl+Q, relaunch, and check that tabs, splits, the window size and position come back.
  - Resume a Claude tab in place: `phase1.md` §Resume, and `features-2026-11-28.md` §Resume in the same tab.
- **New today:**
  - Profiles → "Shells on this PC" → New tab for cmd, WSL or Git Bash. After a restart these come back as the same shell, never PowerShell.
  - A Codex tab comes back ended, with Resume available on click.
- Then just work: Arcminute in Kaava all day. Note friction.

## Sitting 2: what you'll see while working [Real Claude, your normal use]
- **Spy and the status bar:** `features-2026-11-26.md` §1–2.
- **Review cards, the timeline, and Approve / Ask for changes (H-V2):** §5.
- **The collision radar: Interrupt, Hold, Isolate (H-X2):** §6. Two sessions editing the same file shows it.
- **The quota meter:** §7.

## Sitting 3: the phone (H-P2, then H-PA1) [Real Claude: 1–2 prompts]
- **Pairing:** `features-2026-11-28.md` §1.
- **Phone approvals (new):** turn Remote Control on in a Claude tab and let a permission wait about 60 s.
  - The lock screen reads "App · S0N needs you · Bash". It shows no command and no link.
  - One tap opens that session's dialog in Claude. Note whether this works on iOS or Android.
  - If it doesn't, the app opens at the session with **Open in Claude** first.
  - Inside the app: "Waiting: permission · Bash · the command".
  - With Remote Control off: the "isn't on for this session" words.
  - The skip switch (Alerts) stops Kaava's push for a session with a link. Done and Failed still come.

## Sitting 4: the master controller (H-M1) [Safe until Enter, then Real Claude]
- **The Build Map and Mission Control:** `features-2026-11-26.md` §9.
- **The run strip, Team Builder, per-agent models, and the model/effort chip:** `features-2026-11-28.md` §2.
- This unblocks the controller's follow-up list.

## Sitting 5: the Chief of Staff on one small real goal [Real Claude]
- Pick something small in a scratch repo. Use Smart mode, and the architect if you like.
- Watch the board, the questions panel and the leads' reports.
- **Then a change request with a ChatGPT mockup:** `features-2026-11-29.md` H-CM 1–6.
- **Capture:** H-CM 7. It is the real-Edge check that a capture can't reach outside your PC.

## After the weekly usage reset (Monday 2 pm): two real builds [Real Claude]
These are the real test of the Chief of Staff, done once your usage resets, and they matter more than any single checklist.
1. **A greenfield build:** a tiny new project from an idea.
   - Use a ChatGPT mockup if there is one.
   - Run it with the Chief of Staff, Smart mode, and Plan-level leeway.
   - Keep it small: a few screens, about a day of agent work.
2. **A started build:** Arcminute improvements in its existing repo, with a change request partway through.

For each, note:
- whether the plan matched what you meant;
- how often it stopped to ask, and whether that was the right amount;
- the token cost against what you'd have spent with plain Claude sessions;
- whether the Build Map told the truth;
- what you had to do by hand that Kaava should have done.

## Sitting 6: notifications [Safe]
- The Start-menu shortcut, made by your click.
- A real toast for Done, Failed and Needs you.
- Clicking a toast with the window open, and again with it closed.

## Any time: Kaava Terminal (kaava-native M6)
- The hand checks are in kaava-native's `docs/M6-pin-alerts-switcher-resume-a11y.md`.
- They cover the scripts, a notification click, the Ctrl+Tab switcher, Resume, a Codex tab, Narrator with an IME, and the numbers on a quiet PC.

## Also still open
- **Phase 1's round:** `phase1.md`.
- **The tour (O4) and the forecaster (H-U2):** `features-2026-11-26.md` §3 and §7.
- **Recordings** that only you can start: an agent-team run (you turn agent teams on), the radar's self-move (H-X1), and the ACP agents (H-A1, once the adapter is built).
