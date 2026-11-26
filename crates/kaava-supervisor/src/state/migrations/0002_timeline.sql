-- Migration 2: the session timeline (docs/plans/2026-11-27-review-cards-timeline.md, §2.5 and §4).
-- Lane V-A's number; a migration another lane adds in parallel (V-B's `reviews`) may take 2 first,
-- and this one is then renumbered at the merge. Plain columns hold ids, times, sizes and the
-- trigger only; a frame's screen is a sealed blob (P2), whose key id has a column of its own.

-- One row per frame taken (src/timeline/store.rs). Expired by its own `at`, 7 days after it was
-- taken; deleted with its session; cleared by Clear (this tab, and all).
CREATE TABLE timeline_frames (
  session_uuid TEXT NOT NULL REFERENCES sessions ON DELETE CASCADE,
  seq          INTEGER NOT NULL,            -- per session, from 1
  at           INTEGER NOT NULL,            -- Unix ms, when it was taken
  trigger      INTEGER NOT NULL,            -- 1 turn end, 2 needs you, 3 prompt, 4 working, 5 exit
  cols         INTEGER NOT NULL,
  rows         INTEGER NOT NULL,
  key_id       INTEGER NOT NULL,
  format       INTEGER NOT NULL,            -- 1: timeline::frame's encoding, zstd, AES-256-GCM
  raw_len      INTEGER NOT NULL,
  data         BLOB NOT NULL,               -- nonce(12) | ciphertext | tag(16)
  PRIMARY KEY (session_uuid, seq)
);
CREATE INDEX timeline_frames_at ON timeline_frames (at);

-- Git points (§2.5), sealed as `Kind::GitPoint`: the table is here so expiry and Clear cover it
-- from the start; nothing writes it yet.
CREATE TABLE timeline_git (
  session_uuid TEXT NOT NULL REFERENCES sessions ON DELETE CASCADE,
  seq          INTEGER NOT NULL,
  at           INTEGER NOT NULL,
  key_id       INTEGER NOT NULL,
  format       INTEGER NOT NULL,
  data         BLOB NOT NULL,
  PRIMARY KEY (session_uuid, seq)
);
CREATE INDEX timeline_git_at ON timeline_git (at);

-- Per project (RV10): agent tabs get a timeline by default, shell tabs only when turned on.
ALTER TABLE projects ADD COLUMN timeline_agents INTEGER NOT NULL DEFAULT 1;
ALTER TABLE projects ADD COLUMN timeline_shells INTEGER NOT NULL DEFAULT 0;
