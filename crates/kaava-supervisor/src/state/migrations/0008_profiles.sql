-- Migration 0008, step 7: launch profiles (docs/plans/2026-11-27-agent-adapters-and-profiles.md,
-- §2.4; Task B1). A profile is a named set of environment variables for a tab's start, nothing
-- else (AP5). Plain under P1's policy, as settings are: names, base URLs, regions, model names. A
-- variable the user marks secret is kept as a key store id (`secret_id`), never as a value.
CREATE TABLE profiles (
  id         TEXT PRIMARY KEY,               -- a UUID v4, stable
  name       TEXT NOT NULL,
  agent      TEXT NOT NULL,                  -- 'claude' | 'codex' | 'qwen' | 'opencode' | 'shell'
  set_json   TEXT NOT NULL,                  -- [{ name, value | secret_id }]
  unset_json TEXT NOT NULL,                  -- [name]
  created_at INTEGER NOT NULL,               -- Unix ms
  updated_at INTEGER NOT NULL
);

-- A project's default profile (AP7): keyed by the project's folder, as `projects.path` is, so a
-- new tab in that folder starts with it unless the user picks another.
CREATE TABLE project_profiles (
  project    TEXT PRIMARY KEY,
  profile_id TEXT NOT NULL REFERENCES profiles ON DELETE CASCADE
);

-- The profile a tab started with, by id (no foreign key: a deleted profile refuses its Resume with
-- "its profile is gone", naming it), and its name then. Null: "Your environment".
ALTER TABLE sessions ADD COLUMN profile_id TEXT;
ALTER TABLE sessions ADD COLUMN profile_name TEXT;
