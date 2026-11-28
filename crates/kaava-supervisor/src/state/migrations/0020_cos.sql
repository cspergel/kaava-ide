-- Migration 0020, step 19: the Chief of Staff's own settings and records
-- (docs/plans/2026-11-28-chief-of-staff-teams.md, §3.0, §2.7, §2.10 and §5). Kaava writes nothing in
-- the project's Chief of Staff folder (R3): what it keeps is here, plain under P1's policy (paths,
-- ids, words of a fixed set and numbers only; no goal, report or offer text, CS12).
--
-- Each project's folder (relative to the project, `/`-separated), its leeway level (NULL: never set,
-- so its first run starts at Ask) and its heartbeat in minutes.
CREATE TABLE cos_folders (
  project       TEXT PRIMARY KEY,            -- the project's folder, as a tab's cwd (its key)
  folder        TEXT NOT NULL,
  leeway        TEXT,                        -- ask | plan | goal
  heartbeat_min INTEGER NOT NULL DEFAULT 10
);
-- Each offer the user dismissed: Not now, or Never for this.
CREATE TABLE cos_offers (
  project TEXT NOT NULL,
  id      TEXT NOT NULL,                     -- the block's id, or Kaava's (`tries:T04`)
  state   TEXT NOT NULL,                     -- not_now | never
  at      INTEGER NOT NULL,                  -- Unix ms
  PRIMARY KEY (project, id)
);
-- Each finished run (a goal whose lead wrote its `final` line), for the Effect line: numbers only.
CREATE TABLE cos_runs (
  project         TEXT NOT NULL,
  run             TEXT NOT NULL,             -- `<goal slug>@<final line's time>`
  level           TEXT NOT NULL,             -- the leeway level then
  at              INTEGER NOT NULL,          -- Unix ms, when Kaava read it
  tickets         INTEGER NOT NULL,          -- tickets merged (with a started and a done line)
  median_merge_ms INTEGER,                   -- their median started → done
  tokens          INTEGER,                   -- NULL: no figure
  est             INTEGER NOT NULL,          -- 1: estimated, or a part unknown
  reworked        INTEGER NOT NULL,          -- tickets with tries 2 or more
  findings        INTEGER NOT NULL,          -- Spec and Standards findings
  PRIMARY KEY (project, run)
);
