-- Migration 0006 (applied 4th until the other lanes' 0004 and 0005 land: renumbered at the merge):
-- the quota forecaster's usage counts (docs/plans/2026-11-27-quota-forecaster.md, Task 2; QF8).
-- All plain under P2: numbers, ids, model names and transcript paths, never content. Kept 8 days
-- (the daily expiry), and cleared by Clear all.
--
-- Per minute, conversation and model: the four token counts (cache writes by lifetime), counted
-- once per API message. `entry`: 'cli' (Claude Code) or 'sdk' (a plugin's background session).
CREATE TABLE usage_buckets (
  minute        INTEGER NOT NULL,            -- Unix minutes
  conversation  TEXT NOT NULL,               -- Claude's sessionId
  model         TEXT NOT NULL,
  entry         TEXT NOT NULL,
  input         INTEGER NOT NULL DEFAULT 0,
  output        INTEGER NOT NULL DEFAULT 0,
  cache_write_5m INTEGER NOT NULL DEFAULT 0,
  cache_write_1h INTEGER NOT NULL DEFAULT 0,
  cache_read    INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (minute, conversation, model, entry)
);

-- How far each transcript has been counted, by its file identity (volume serial and file index:
-- the same across a move), written in the same transaction as the counts it covers, so a crash
-- never counts a line twice. `keys`: the last messages counted in it (`sessionId`, `message.id`,
-- `requestId`, output), one per line, so a message split across the offset still counts once.
CREATE TABLE usage_files (
  volume        INTEGER NOT NULL,
  file_index    INTEGER NOT NULL,
  path          TEXT NOT NULL,
  read_to       INTEGER NOT NULL,            -- the end of the last whole line counted
  keys          TEXT NOT NULL DEFAULT '',
  last_read     INTEGER NOT NULL,            -- Unix ms
  PRIMARY KEY (volume, file_index)
);

-- Limit hits seen (an API-error record with `error: "rate_limit"`), and the window's estimated level
-- then (QF5's learned ceiling).
CREATE TABLE usage_events (
  at            INTEGER NOT NULL,            -- Unix ms
  conversation  TEXT NOT NULL,
  limit_type    TEXT NOT NULL,               -- `rateLimitType` as written
  resets_at     INTEGER,                     -- Unix s
  level_cost_eq REAL,
  level_tokens  INTEGER,
  PRIMARY KEY (at, conversation)
);

-- Conversations that were a Kaava tab's: their usage is the tab's (not "another terminal") after a
-- restart too.
CREATE TABLE usage_kaava (
  conversation  TEXT PRIMARY KEY,
  at            INTEGER NOT NULL             -- Unix ms, when it was linked
);
