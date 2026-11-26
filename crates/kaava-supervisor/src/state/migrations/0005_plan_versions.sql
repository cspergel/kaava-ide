-- Migration 0005 (the step after 0003 here): the Build Map's plan versions (the controller plan,
-- docs/plans/2026-11-26-master-controller.md, M1.5; §2.4 "Revisions"). Numbered 0005: 0004 is
-- kept for the lane that takes it first; at a merge the file order in db.rs's MIGRATIONS is the
-- schema's order. Append only.
--
-- Each version of a project's plan file Kaava saw, parsed and sealed (Kind::PlanVersion): the
-- revision banner compares the newest two, M2's timeline scrubs them. The plan's text is sealed;
-- the plain columns are the project's folder key (as the projects table keeps folders), the time
-- and a hash of the parsed plan. The newest 200 per project are kept; they expire with the
-- timeline's frames (state/expiry.rs) and go with Clear.
CREATE TABLE plan_versions (
  project     TEXT NOT NULL,                 -- the project's folder, lowercased (plan_watch::key_of)
  seen_at     INTEGER NOT NULL,              -- Unix ms
  hash        TEXT NOT NULL,                 -- of the parsed plan, hex
  plan_sealed BLOB NOT NULL,                 -- key id | record (seal.rs, Sealed::to_column)
  PRIMARY KEY (project, seen_at)
);
