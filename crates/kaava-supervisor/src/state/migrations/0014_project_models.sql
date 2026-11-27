-- Migration 0014, step 13: a project's model and effort for its new Claude tabs, and the record of
-- each change Kaava made to a project's Claude settings with the user's approval
-- (docs/plans/2026-11-27-agent-adapters-and-profiles.md, "Decided 2026-11-27 (the user):
-- per-project model and effort"). Plain under P1's policy, as settings are: a model's name and an
-- effort level.

-- Keyed by the project's folder, as `project_profiles` is: a new Claude tab in that folder gets
-- them in its environment (ANTHROPIC_MODEL, CLAUDE_CODE_EFFORT_LEVEL). A row with neither is
-- deleted, never kept.
CREATE TABLE project_models (
  project    TEXT PRIMARY KEY,
  model      TEXT,
  effort     TEXT,
  updated_at INTEGER NOT NULL                -- Unix ms
);

-- Every approved write to a project's `.claude/settings.local.json`: what changed (one key, its
-- value before and after as JSON text, null for absent), when, and in which project. Kept.
CREATE TABLE claude_setting_writes (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,
  file    TEXT NOT NULL,
  key     TEXT NOT NULL,
  before  TEXT,
  after   TEXT,
  at      INTEGER NOT NULL                   -- Unix ms
);
