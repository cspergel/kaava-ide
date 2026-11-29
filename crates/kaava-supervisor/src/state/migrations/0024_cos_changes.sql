-- Migration 0024, step 23 (numbered at merge: the next free one after 0023): change requests and
-- mockups (docs/plans/2026-11-29-change-requests-and-mockups.md, §3.2, §3.6, §3.7, §2.8).
--
-- Plain under P1's policy: project keys, paths, hashes, fixed words and numbers only. No change
-- text, no note text, no image bytes (the inbox's files are in Kaava's data folder, `inbox\`, and
-- the captures sealed in `captures\`).

-- The frozen spec revisions Kaava has seen (§3.2): a frozen file whose hash changes after Kaava
-- first saw it is flagged, never fixed.
CREATE TABLE spec_revs (
  project TEXT NOT NULL,                     -- the project's folder (its key)
  goal    TEXT NOT NULL,                     -- the goal's folder name
  rev     INTEGER NOT NULL,                  -- `spec-revs/rev-<rev>.md`
  sha256  TEXT NOT NULL,                     -- its bytes' hash when first seen (hex)
  seen_at INTEGER NOT NULL,                  -- Unix ms
  PRIMARY KEY (project, goal, rev)
);

-- The files staged for a lead (§3.6): deleted from the folder once the lead's copy is seen, after
-- 7 days, on Remove, and by Clear all. The original file name is never stored.
CREATE TABLE inbox (
  id        TEXT PRIMARY KEY,                -- `ib-<YYYYMMDD-HHMMSS>-<8 hex of the sha256>`
  project   TEXT NOT NULL,
  path      TEXT NOT NULL,                   -- the staged file, in Kaava's data folder
  sha256    TEXT NOT NULL,
  bytes     INTEGER NOT NULL,
  kind      TEXT NOT NULL,                   -- png, jpeg, webp, gif, svg, html
  at        INTEGER NOT NULL,                -- Unix ms: staged
  state     TEXT NOT NULL,                   -- staged | copied
  copied_to TEXT                             -- where the lead's copy was seen, relative to the project
);
CREATE INDEX inbox_project ON inbox (project, at);

-- The user's "Allow for this project" for Capture (§3.7).
CREATE TABLE capture_origins (
  project TEXT NOT NULL,
  origin  TEXT NOT NULL,                     -- `http://localhost:5173`
  PRIMARY KEY (project, origin)
);

-- The captures kept (§3.7): each file sealed under the day keys in `captures\`; 7 days, 64 MiB a
-- project (oldest first out), Clear all.
CREATE TABLE captures (
  id      TEXT PRIMARY KEY,                  -- `cap-<YYYYMMDD-HHMMSS>-<4 hex>`
  project TEXT NOT NULL,
  path    TEXT NOT NULL,                     -- the sealed file, in Kaava's data folder
  at      INTEGER NOT NULL,                  -- Unix ms
  w       INTEGER NOT NULL,
  h       INTEGER NOT NULL,
  bytes   INTEGER NOT NULL,                  -- the sealed file's size
  screen  TEXT                               -- the screen name the user gave (a slug)
);
CREATE INDEX captures_project ON captures (project, at);

-- Each screen's look over time (§2.8, "Decided 2026-11-29"): a review block read, as counts.
CREATE TABLE look_history (
  project         TEXT NOT NULL,
  goal            TEXT NOT NULL,
  screen          TEXT NOT NULL,
  mockup          TEXT,                      -- the mockup file the review named
  at              INTEGER NOT NULL,          -- the review file's time (Unix ms)
  rev             INTEGER,                   -- the spec revision then
  verdict         TEXT NOT NULL,             -- matches | close | differs | no_shot | unknown
  notes           INTEGER NOT NULL,          -- its notes, counted
  look_total      INTEGER,                   -- the look score's criteria summed, and how many
  look_n          INTEGER,
  usability_total INTEGER,                   -- the usability score's, likewise
  usability_n     INTEGER,
  PRIMARY KEY (project, goal, screen, at)
);
