-- Migration 0009, step 8: the key store (docs/plans/2026-11-27-agent-adapters-and-profiles.md,
-- §2.5; Task B2). Each key is wrapped by DPAPI on its own (CurrentUser, never a prompt), with the
-- entropy `kaava-secret-v1:<id>`, so a wrapped key moved to another row does not open. Not under
-- the day keys: those expire after 8 days (P3), and a key must not. `name` is the user's label
-- ("OpenRouter key"), never the value.
CREATE TABLE secrets (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,  -- never reused: a profile names a key by its id
  name    TEXT NOT NULL,
  wrapped BLOB NOT NULL,
  set_at  INTEGER NOT NULL,                   -- Unix ms
  used_at INTEGER
);
