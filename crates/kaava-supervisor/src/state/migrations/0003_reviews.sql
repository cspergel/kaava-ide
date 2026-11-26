-- Migration 3: the review marks (docs/plans/2026-11-27-review-cards-timeline.md, Task 5; RV2, RV6).
-- Numbered after the timeline lane's 0002_timeline.sql (timeline_frames, timeline_git); append
-- only.
--
-- One row per Approve: Kaava's own mark that the user reviewed a session's work up to this point
-- (a checkpoint). Plain under P2: ids, an offset, an object id and times, no content. The review's
-- window starts at a session's latest row. Rows go with their session (ON DELETE CASCADE).
CREATE TABLE reviews (
  session_uuid      TEXT NOT NULL REFERENCES sessions ON DELETE CASCADE,
  seq               INTEGER NOT NULL,          -- 1, 2, ... per session
  conversation_id   TEXT,                      -- the agent's conversation then (none: not linked)
  transcript_offset INTEGER,                   -- its transcript's length then (none: not found)
  head              TEXT,                      -- the worktree's HEAD then, a full object id
  at                INTEGER NOT NULL,          -- Unix ms
  PRIMARY KEY (session_uuid, seq)
);
