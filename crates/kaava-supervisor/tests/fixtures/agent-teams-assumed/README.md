# Agent teams: an ASSUMED layout, to confirm by recording

**Not recorded.** No agent-team run has been recorded yet (the Spy plan's H2; the controller plan's
H-M3.1). Claude Code's docs name the folders (`teams/<team>/config.json`, `teams/<team>/inboxes/`,
`tasks/<team>/`) but not the JSON inside them. These files are what Kaava's reader
(`src/agents/claude/teams.rs`) is built against until a recording replaces them:

- `teams/<team>/config.json`: `leadSessionId` (the lead's conversation id), `members` (each `name`,
  `agentType`; the lead is `team-lead`). Deleted when the lead's session ends.
- `tasks/<team>/<id>.json`: `id`, `subject`, `status` (`pending`, `in_progress`, `completed`),
  `owner`, `blockedBy`. Other files there (`.lock`, `.highwatermark`) are not tasks.

Unknown fields are ignored. `4.json` is cut short on purpose (a bad file is named, never a crash);
`5.json` has a status this reader doesn't know and fields it ignores.

When a recording exists, replace these with its cleaned files and the Claude Code version, and
adjust the reader to match.
