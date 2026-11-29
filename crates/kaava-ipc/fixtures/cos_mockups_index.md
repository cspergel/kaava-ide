# Mockups (a sample of `{root}/mockups/index.md`: docs/plans/2026-11-29-change-requests-and-mockups.md, §3.3)

The lead's index of the goal folders' mockups: prose, and one `kaava-mockups` block (the newest is
read, strict JSON). The mockups are the source of truth for the look. A replaced mockup is marked
`superseded_by`, never removed; a screen's current mockup is its entry with no `superseded_by`. It
holds, on purpose: a replaced screen (themes), an HTML mockup (account-narrow), and an entry whose
file is not in the folder (login). The `cos_changes` entry of `cos_change_msgs.json` shows this
index as the supervisor sends it.

- themes: the ChatGPT mockup of 2026-11-29 (C1), dark variant only.
- settings: the first interview's mockup.

```kaava-mockups
{ "v": 1, "mockups": [
  { "screen": "themes", "file": "mockups/2026-11-29-themes.png", "added": "2026-11-29", "change": "C1",
    "source": "chatgpt", "supersedes": "mockups/2026-11-28-themes.png", "notes": "dark variant only" },
  { "screen": "themes", "file": "mockups/2026-11-28-themes.png", "added": "2026-11-28",
    "superseded_by": "mockups/2026-11-29-themes.png" },
  { "screen": "settings", "file": "mockups/2026-11-28-settings.png", "added": "2026-11-28", "source": "chatgpt" },
  { "screen": "account-narrow", "file": "mockups/2026-11-28-account-narrow.html", "added": "2026-11-28", "source": "chatgpt" },
  { "screen": "login", "file": "mockups/2026-11-27-login.png", "added": "2026-11-27" }
]}
```
