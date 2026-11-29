-- Migration 0023, step 22: the Chief of Staff goals Kaava has read in each project (E2E run 4,
-- docs/plans/2026-11-28-chief-of-staff-teams.md). "Leeway: Ask (first run)" showed on a second goal:
-- its lead works in a fresh worktree off the main checkout, which never got the first goal's folder,
-- so nothing on disk said there had been one. Kaava's own record says so.
--
-- Plain under P1's policy: a project key and a goal's folder name (a slug) only; no goal text.
CREATE TABLE cos_goals (
  project TEXT NOT NULL,                     -- the project's folder (its key)
  slug    TEXT NOT NULL,                     -- the goal's folder name under the Chief of Staff folder
  at      INTEGER NOT NULL,                  -- Unix ms: when Kaava first read it
  PRIMARY KEY (project, slug)
);
