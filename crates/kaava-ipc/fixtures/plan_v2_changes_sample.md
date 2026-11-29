# Build plan (a v2 sample after two change requests: docs/plans/2026-11-29-change-requests-and-mockups.md, §3.1)

The same schema as `plan_v2_sample.md` (`kaava.build-plan/2`): every addition is optional, so an
older reader shows this plan as before, with `reopened` and `cancelled` as unknown states. It holds,
on purpose: two reopened tickets (T05 merged before C1, T06 not), a cancelled one with its reason
(T07) and one a later ticket still waits on (T08 after T07), a re-split (T04 into T10 and T11), an
added ticket (T09) whose `changes` also names a change no entry has (C9), a look-only design pass
(T12, C2), the phase's `spec_rev`, and the plan's `changes`. The `plan_changes` entry of
`cos_change_msgs.json` is this plan as the supervisor sends it (its frontier shows only what the
cancelled rules decide: Ready, Blocked, `cancelled`, `waits_on_cancelled`).

```json
{
  "schema": "kaava.build-plan/2",
  "title": "Settings page",
  "cos": { "folder": "docs/cos/settings-page", "integration": "cos/settings-page" },
  "phases": [{ "id": "S1", "name": "Settings page (spec)", "spec": "docs/cos/settings-page/spec.md", "spec_rev": 2 }],
  "tasks": [
    { "id": "T01", "phase": "S1", "name": "Settings shell", "state": "done", "merged": "9f8e7d6" },
    { "id": "T04", "phase": "S1", "name": "Theme store", "state": "cancelled", "changes": ["C1"], "split_into": ["T10", "T11"], "why": "re-split (C1)" },
    { "id": "T05", "phase": "S1", "name": "Themes UI", "state": "reopened", "after": ["T01"], "merged": "a1b2c3d", "rev": 2, "changes": ["C1"], "mockups": ["themes"] },
    { "id": "T06", "phase": "S1", "name": "Theme preview", "state": "reopened", "after": ["T05"], "rev": 2, "changes": ["C1"], "mockups": ["themes"] },
    { "id": "T07", "phase": "S1", "name": "Font picker", "state": "cancelled", "changes": ["C1"], "why": "font picker dropped (C1)" },
    { "id": "T08", "phase": "S1", "name": "Font preview", "state": "not_started", "after": ["T07"] },
    { "id": "T09", "phase": "S1", "name": "Theme import", "state": "not_started", "after": ["T01"], "rev": 2, "changes": ["C1", "C9"] },
    { "id": "T10", "phase": "S1", "name": "Theme store: read", "state": "not_started", "after": ["T01"], "rev": 2, "changes": ["C1"], "split_from": "T04" },
    { "id": "T11", "phase": "S1", "name": "Theme store: write", "state": "not_started", "after": ["T10"], "rev": 2, "changes": ["C1"], "split_from": "T04" },
    { "id": "T12", "phase": "S1", "name": "Themes design pass", "state": "not_started", "after": ["T05"], "changes": ["C2"], "mockups": ["themes"], "kind": "design_pass" }
  ],
  "revisions": [{ "at": "2026-11-29T14:31:00Z", "by": "kaava-lead", "summary": "C1: spec rev 2, 2 reopened, 1 added, 1 cancelled, T04 re-split" }],
  "changes": [
    { "id": "C1", "at": "2026-11-29T14:02:00Z", "kind": "feature", "summary": "themes follow the new mockup; font picker dropped", "rev": 2, "state": "applied",
      "reopened": ["T05", "T06"], "added": ["T09"], "cancelled": ["T07"], "resplit": [{ "from": "T04", "into": ["T10", "T11"] }], "mockups": ["mockups/2026-11-29-themes.png"],
      "record": "docs/cos/settings-page/changes/C1.md" },
    { "id": "C2", "at": "2026-11-29T15:00:00Z", "kind": "design", "summary": "themes follow themes-v2; look only", "state": "replanning", "added": ["T12"], "mockups": ["mockups/2026-11-29-themes.png"],
      "record": "docs/cos/settings-page/changes/C2.md" }
  ]
}
```
