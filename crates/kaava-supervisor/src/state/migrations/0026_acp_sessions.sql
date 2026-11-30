-- Migration 0026, step 25: ACP sessions (docs/plans/2026-11-29-acp-adapter.md, §2.6 and AX7). Only
-- what a Resume needs, by id: the agent (Kaava's own table id, or `acp:custom`), its label (Kaava's
-- name for it, or the user's for a custom command), the agent's session id, the folder, the launch
-- profile's id, how it can be resumed as its agent last advertised (`load`, `resume`, or NULL), and
-- when it started and ended (Unix ms). Plain under P1's policy: no message, tool call, command or
-- path of the conversation is ever kept (D11). Clear all deletes it.
CREATE TABLE acp_sessions (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  agent      TEXT NOT NULL,
  label      TEXT NOT NULL,
  conv_id    TEXT,
  cwd        TEXT NOT NULL,
  profile_id TEXT,
  resume     TEXT,
  started    INTEGER NOT NULL,
  ended      INTEGER
);
CREATE INDEX acp_sessions_started ON acp_sessions (started);
