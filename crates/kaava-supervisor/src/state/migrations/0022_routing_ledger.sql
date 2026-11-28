-- Migration 0022, step 21: Smart mode's routing ledger (docs/plans/2026-11-28-chief-of-staff-teams.md,
-- Part S, §S.5). Each spawn a Smart (or Fixed) team lead reported in its report file's `spawned`: the
-- choice (model and effort) against its outcome, so Kaava can offer a brief change once there is
-- enough evidence. Kaava never applies one: Accept is the agent-files preview's Approve.
--
-- Plain under P1's policy: tags of a fixed set and numbers only. No prompt, goal or report text:
-- the model is its alias (`haiku`, `sonnet`, `opus`, `fable`, `other`), the effort one of Claude
-- Code's words, the outcome `pass`, `fail`, `retried` or `other`, the role one of the Chief of
-- Staff's roles or `other`, the area a slug, the size S, M or L. Expires after 90 days; Clear all
-- deletes it.
CREATE TABLE routing_ledger (
  project TEXT NOT NULL,                     -- the project's folder (its key)
  lead    TEXT NOT NULL,                     -- the lead's agent name (its report file's)
  spawn   TEXT NOT NULL,                     -- the spawn's identity in the lead's file (tags only)
  at      INTEGER NOT NULL,                  -- Unix ms: its report line's time, else when read
  role    TEXT NOT NULL,
  area    TEXT,                              -- its ticket's area, as a slug
  size    TEXT,                              -- its ticket's size: S | M | L
  model   TEXT NOT NULL,
  effort  TEXT,
  outcome TEXT NOT NULL,
  tries   INTEGER NOT NULL,
  tokens  INTEGER,                           -- NULL: not reported
  PRIMARY KEY (project, lead, spawn)
);
CREATE INDEX routing_ledger_at ON routing_ledger (at);
