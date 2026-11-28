# Build plan (a v2 sample: docs/plans/2026-11-28-chief-of-staff-teams.md, §3.1)

The Chief of Staff's task graph: a phase per spec, a task per ticket, `after` as the blocking edges.
The supervisor's reader (`build_plan.rs`) and its frontier, and the desktop's Graph view, are tested
against this file. It holds, on purpose: a cycle (T05 ↔ T06), a dangling `after` (T09), a repeated
id (the second T03), an L-sized task (T04) and an unknown state (T07).

```json
{
  "schema": "kaava.build-plan/2",
  "title": "Offline reading",
  "cos": { "folder": "docs/cos/offline-reading", "integration": "cos/offline-reading" },
  "phases": [{ "id": "S1", "name": "Offline reading (spec)", "spec": "docs/cos/offline-reading/spec.md" }],
  "tasks": [
    { "id": "T01", "phase": "S1", "name": "Schema", "state": "done", "area": "supervisor", "size": "S",
      "ticket": "docs/cos/offline-reading/tickets/01-schema.md", "tries": 1, "merged": "a1b2c3d" },
    { "id": "T02", "phase": "S1", "name": "Cache schema", "does": "keeps pages", "state": "working", "after": ["T01"],
      "area": "supervisor", "size": "M", "ticket": "docs/cos/offline-reading/tickets/02-cache-schema.md",
      "owner": "kaava-supervisor-lead", "branch": "worktree-agent-a2", "context": ["interfaces#cache", "commands#tests"],
      "model": "opus", "effort": "medium", "tries": 1 },
    { "id": "T03", "phase": "S1", "name": "Reader", "state": "not_started", "after": ["T01"], "area": "desktop", "size": "M" },
    { "id": "T03", "phase": "S1", "name": "Reader again", "state": "not_started" },
    { "id": "T04", "phase": "S1", "name": "Resume", "state": "not_started", "after": ["T02", "T09"], "area": "desktop", "size": "L" },
    { "id": "T05", "phase": "S1", "name": "Loop A", "state": "not_started", "after": ["T06"] },
    { "id": "T06", "phase": "S1", "name": "Loop B", "state": "not_started", "after": ["T05"] },
    { "id": "T07", "phase": "S1", "name": "Odd", "state": "paused", "after": ["T01"], "area": "desktop" }
  ],
  "revisions": [{ "at": "2026-11-28T14:02:00Z", "by": "S01", "summary": "tickets written", "reason": "the interview's confirm" }]
}
```
